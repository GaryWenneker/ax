//! The per-node replication credential of a replica.
//!
//! A replica pairs once: it presents the project's shared key to the
//! primary's `/v1/enrollment` route, and the primary answers with a credential
//! that belongs to this node alone. The replica keeps that credential in a
//! file only its user can read (`~/.ax/server/node-credentials/`, mode 0600)
//! and sends it on every replication request. The shared key is accepted for
//! enrollment only.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Header that carries an existing node credential on a repeated enrollment.
pub const CREDENTIAL_HEADER: &str = "x-ax-node-credential";

/// What an operator does when a node has no usable credential.
pub const REPAIR_HINT: &str = "Pair this node again: run `ax server enroll --config <file>` on the replica, or reconnect it under Settings > Replication in the Command Center";

/// Largest enrollment reply a replica reads.
const MAX_ENROLLMENT_BYTES: usize = 16 * 1024;

/// A credential the primary issued: `axn_` and a random ASCII secret.
pub fn valid(token: &str) -> bool {
    token.starts_with("axn_")
        && (40..=256).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn file_name(primary_url: &str, node_id: &str) -> String {
    let key = format!("{}\n{node_id}", primary_url.trim_end_matches('/'));
    format!("{}.token", blake3::hash(key.as_bytes()).to_hex())
}

fn home() -> Result<PathBuf, String> {
    ax_utils::paths::home_dir().ok_or_else(|| "cannot locate the home directory".into())
}

/// The credential file for this node at this primary.
pub fn path(primary_url: &str, node_id: &str) -> Result<PathBuf, String> {
    Ok(path_in(&home()?, primary_url, node_id))
}

/// [`path`] under an explicit home directory.
pub fn path_in(home: &Path, primary_url: &str, node_id: &str) -> PathBuf {
    home.join(".ax")
        .join("server")
        .join("node-credentials")
        .join(file_name(primary_url, node_id))
}

/// The stored credential, or `None` when this node was never paired.
pub fn load(primary_url: &str, node_id: &str) -> Result<Option<String>, String> {
    load_in(&home()?, primary_url, node_id)
}

/// [`load`] under an explicit home directory.
pub fn load_in(home: &Path, primary_url: &str, node_id: &str) -> Result<Option<String>, String> {
    let path = path_in(home, primary_url, node_id);
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot read the node credential: {error}")),
        Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => {
            return Err(format!(
                "the node credential {} is not a regular file",
                path.display()
            ))
        }
        Ok(_) => {}
    }
    let bytes = ax_utils::fs_safe::read_bounded(&path, 1024)
        .map_err(|error| format!("cannot read the node credential: {error}"))?;
    let token = String::from_utf8(bytes)
        .map_err(|_| "the stored node credential is invalid".to_string())?
        .trim()
        .to_owned();
    if !valid(&token) {
        return Err(format!(
            "the stored node credential {} is invalid. {REPAIR_HINT}",
            path.display()
        ));
    }
    Ok(Some(token))
}

/// The stored credential; an error that tells the operator to pair again when
/// there is none.
pub fn require(primary_url: &str, node_id: &str) -> Result<String, String> {
    load(primary_url, node_id)?.ok_or_else(|| {
        format!("This node has no replication credential for {primary_url}. {REPAIR_HINT}.")
    })
}

/// Store the credential, readable by the current user only.
pub fn save(primary_url: &str, node_id: &str, token: &str) -> Result<(), String> {
    save_in(&home()?, primary_url, node_id, token)
}

/// [`save`] under an explicit home directory.
pub fn save_in(home: &Path, primary_url: &str, node_id: &str, token: &str) -> Result<(), String> {
    if !valid(token) {
        return Err("the primary returned an invalid node credential".into());
    }
    let path = path_in(home, primary_url, node_id);
    ax_utils::fs_safe::atomic_write_private(&path, token.as_bytes())
        .map_err(|error| format!("cannot save the node credential: {error}"))
}

/// Forget the credential. A missing file is not an error.
pub fn remove(primary_url: &str, node_id: &str) -> Result<(), String> {
    remove_in(&home()?, primary_url, node_id)
}

/// [`remove`] under an explicit home directory.
pub fn remove_in(home: &Path, primary_url: &str, node_id: &str) -> Result<(), String> {
    match std::fs::remove_file(path_in(home, primary_url, node_id)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("cannot remove the node credential: {error}")),
    }
}

/// Pair this node with its primary.
///
/// Sends the project's shared key, plus the node's stored credential when it
/// has one. A first enrollment returns a new credential, which is stored
/// before this returns. Returns the primary's enrollment reply.
pub async fn enroll(
    primary_url: &str,
    node_id: &str,
    shared_key: &str,
) -> Result<serde_json::Value, String> {
    enroll_in(&home()?, primary_url, node_id, shared_key).await
}

/// [`enroll`] under an explicit home directory.
pub async fn enroll_in(
    home: &Path,
    primary_url: &str,
    node_id: &str,
    shared_key: &str,
) -> Result<serde_json::Value, String> {
    crate::server_config::validate_primary_url(primary_url)?;
    let url = reqwest::Url::parse(primary_url)
        .map_err(|e| e.to_string())?
        .join("/v1/enrollment")
        .map_err(|e| e.to_string())?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    // A credential that cannot be read is useless; pairing again is the remedy
    // every load error names, so set it aside and pair as a new node.
    let stored = match load_in(home, primary_url, node_id) {
        Ok(stored) => stored,
        Err(error) => {
            tracing::warn!("{error}; discarding it and pairing again");
            remove_in(home, primary_url, node_id).map_err(|remove| {
                format!(
                    "{remove}. Delete {} by hand and pair again",
                    path_in(home, primary_url, node_id).display()
                )
            })?;
            None
        }
    };
    let mut request = client
        .post(url)
        .bearer_auth(shared_key)
        .header("x-ax-node-id", node_id);
    if let Some(stored) = &stored {
        request = request.header(CREDENTIAL_HEADER, stored);
    }
    let mut response = request
        .send()
        .await
        .map_err(|e| format!("Cannot reach Primary: {e}"))?;
    match response.status().as_u16() {
        200..=299 => {}
        409 => {
            return Err(format!(
                "Primary enrollment failed: node {node_id} is already paired with another credential. On the primary, revoke the node and allow it to enroll again, then pair it again."
            ))
        }
        _ => return Err(format!("Primary enrollment failed: {}", response.status())),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > MAX_ENROLLMENT_BYTES {
            return Err("Enrollment response too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let body: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    // The caller reports an incompatible protocol with the versions involved.
    if body["protocol_version"] != 3 {
        return Ok(body);
    }
    match body["node_credential"].as_str() {
        Some(issued) => save_in(home, primary_url, node_id, issued)?,
        // A primary that knows the stored credential issues no new one.
        None if stored.is_some() => {}
        // An older primary answers without a credential; data requests would fail.
        None => {
            return Err(
                "Primary did not issue a node credential; update the primary and pair again".into(),
            )
        }
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_primary_issued_credentials_are_valid() {
        assert!(valid(&format!("axn_{}", "a".repeat(64))));
        assert!(!valid(&"a".repeat(64)));
        assert!(!valid("axn_short"));
        assert!(!valid(&format!("axn_{} ", "a".repeat(64))));
    }

    /// A primary that issues a credential on the first pairing, accepts it on
    /// the next one, and refuses the shared key alone for a paired node.
    async fn primary() -> String {
        use axum::http::{HeaderMap, StatusCode};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let issued = format!("axn_{}", "c".repeat(64));
        let app = axum::Router::new().route(
            "/v1/enrollment",
            axum::routing::post(move |headers: HeaderMap| {
                let issued = issued.clone();
                async move {
                    let presented = headers
                        .get(CREDENTIAL_HEADER)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    let body = |credential: Option<String>| {
                        axum::Json(serde_json::json!({
                            "protocol_version": 3,
                            "cluster_id": "team",
                            "project_ids": ["project"],
                            "node_credential": credential,
                        }))
                    };
                    match (
                        headers.get("x-ax-node-id").and_then(|v| v.to_str().ok()),
                        presented,
                    ) {
                        (Some("paired"), None) => Err(StatusCode::CONFLICT),
                        (_, Some(credential)) if credential == issued => Ok(body(None)),
                        (Some(_), _) => Ok(body(Some(issued))),
                        (None, _) => Err(StatusCode::UNAUTHORIZED),
                    }
                }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn pairing_stores_the_issued_credential_and_presents_it_next_time() {
        let home = tempfile::tempdir().unwrap();
        let primary = primary().await;
        let key = "k".repeat(48);
        assert_eq!(load_in(home.path(), &primary, "node").unwrap(), None);
        let first = enroll_in(home.path(), &primary, "node", &key)
            .await
            .unwrap();
        let stored = load_in(home.path(), &primary, "node").unwrap().unwrap();
        assert_eq!(first["node_credential"].as_str(), Some(stored.as_str()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path_in(home.path(), &primary, "node"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // The second pairing presents the stored credential and keeps it.
        let again = enroll_in(home.path(), &primary, "node", &key)
            .await
            .unwrap();
        assert!(again["node_credential"].is_null());
        assert_eq!(
            load_in(home.path(), &primary, "node").unwrap(),
            Some(stored)
        );
        // An id another node already paired under is refused with the way out.
        let error = enroll_in(home.path(), &primary, "paired", &key)
            .await
            .unwrap_err();
        assert!(error.contains("already paired"), "{error}");
        assert_eq!(load_in(home.path(), &primary, "paired").unwrap(), None);
        // A replica that never paired gets the pairing instructions.
        remove_in(home.path(), &primary, "node").unwrap();
        assert!(load_in(home.path(), &primary, "node").unwrap().is_none());
    }

    #[tokio::test]
    async fn pairing_again_replaces_a_corrupt_stored_credential() {
        let home = tempfile::tempdir().unwrap();
        let primary = primary().await;
        let key = "k".repeat(48);
        let path = path_in(home.path(), &primary, "node");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"truncated").unwrap();
        // Loading names the remedy: pair again.
        let error = load_in(home.path(), &primary, "node").unwrap_err();
        assert!(error.contains("ax server enroll"), "{error}");
        // That remedy works: the bad file is set aside and a new credential stored.
        let reply = enroll_in(home.path(), &primary, "node", &key)
            .await
            .unwrap();
        let stored = load_in(home.path(), &primary, "node").unwrap().unwrap();
        assert_eq!(reply["node_credential"].as_str(), Some(stored.as_str()));
    }

    #[test]
    fn each_primary_and_node_has_its_own_file() {
        let a = file_name("https://primary.example", "n1");
        assert_eq!(a, file_name("https://primary.example/", "n1"));
        assert_ne!(a, file_name("https://primary.example", "n2"));
        assert_ne!(a, file_name("https://other.example", "n1"));
    }
}

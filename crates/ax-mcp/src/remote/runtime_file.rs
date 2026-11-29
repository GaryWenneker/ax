//! Announces a running remote MCP server to local tools.
//!
//! While `ax mcp remote serve` runs, it keeps one small JSON file in
//! [`ax_utils::paths::remote_runtime_dir`] with its loopback address and the
//! project MCP addresses on it. ax-admin reads these files to offer the local
//! server without the user typing its port. The file holds no credential and no
//! project root.
//!
//! When the server was started from a configuration file, the file also records
//! how to start it again (binary, configuration path, bind address and the port
//! it actually used). On a clean stop the file is kept with `"state": "stopped"`
//! so ax-admin can offer to start it on the same address; without those
//! details it is removed.
use ax_global_db::remote_mcp_publications::PublisherSnapshot;
use serde_json::json;
use std::{
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
};

/// Format version of the file. A reader skips files with another version.
pub const RUNTIME_FILE_VERSION: u32 = 1;

/// How this server was started, so a local tool can start it again.
#[derive(Clone)]
pub struct Launch {
    pub config: PathBuf,
    pub bind: IpAddr,
    pub socket: Option<PathBuf>,
}

/// Marks the announcement stopped (or removes it) when the server stops,
/// unless another process has replaced it in the meantime.
pub struct RuntimeFile {
    path: PathBuf,
    pid: u32,
    value: serde_json::Value,
}

/// The loopback address a local client reaches the listener on, or `None` when
/// the listener is bound to a specific non-loopback address.
fn loopback_origin(addr: SocketAddr) -> Option<String> {
    let host = match addr.ip() {
        IpAddr::V4(ip) if ip.is_loopback() => ip.to_string(),
        IpAddr::V4(ip) if ip.is_unspecified() => "127.0.0.1".into(),
        IpAddr::V6(ip) if ip.is_loopback() || ip.is_unspecified() => "[::1]".into(),
        _ => return None,
    };
    Some(format!("http://{host}:{}", addr.port()))
}

fn contents(
    snapshot: &PublisherSnapshot,
    origin: &str,
    pid: u32,
    port: u16,
    launch: Option<&Launch>,
) -> serde_json::Value {
    let start = launch.and_then(|launch| {
        let config = launch.config.canonicalize().ok()?;
        let binary = std::env::current_exe().ok()?.canonicalize().ok()?;
        Some(json!({
            "axBinary": binary,
            "configPath": config,
            "bind": launch.bind.to_string(),
            "port": port,
            "socket": launch.socket,
        }))
    });
    json!({
        "version": RUNTIME_FILE_VERSION,
        "state": "running",
        "pid": pid,
        "start": start,
        "label": snapshot.label,
        "localUrl": origin,
        "publicUrl": snapshot.public_origin,
        "startedAt": ax_global_db::remote_mcp_publications::now(),
        "projects": snapshot.projects.iter().map(|p| json!({
            "id": p.remote_project_id,
            "label": p.project_label,
            "localUrl": format!("{origin}/projects/{}/mcp", p.remote_project_id),
            "publicUrl": p.endpoint_url,
        })).collect::<Vec<_>>(),
    })
}

impl RuntimeFile {
    /// Writes the announcement. A failure is logged, never fatal: discovery is
    /// a convenience and the server works without it.
    pub fn announce(
        snapshot: &PublisherSnapshot,
        addr: SocketAddr,
        launch: Option<&Launch>,
    ) -> Option<Self> {
        let origin = loopback_origin(addr)?;
        let dir = ax_utils::paths::remote_runtime_dir()?;
        let pid = std::process::id();
        let value = contents(snapshot, &origin, pid, addr.port(), launch);
        match write(&dir, &snapshot.id, &value) {
            Ok(path) => Some(Self { path, pid, value }),
            Err(error) => {
                tracing::warn!("remote MCP could not announce its local address: {error}");
                None
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for RuntimeFile {
    fn drop(&mut self) {
        let ours = std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|value| value.get("pid").and_then(|p| p.as_u64()))
            == Some(u64::from(self.pid));
        if !ours {
            return;
        }
        if self.value["start"].is_object() {
            let mut stopped = self.value.clone();
            stopped["state"] = json!("stopped");
            stopped["pid"] = serde_json::Value::Null;
            if let Some(dir) = self.path.parent() {
                let id = self
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                if write(dir, id, &stopped).is_ok() {
                    return;
                }
            }
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

fn write(dir: &Path, publisher: &str, value: &serde_json::Value) -> std::io::Result<PathBuf> {
    // The publisher id is a hex fingerprint; anything else would be a bug.
    if publisher.is_empty() || !publisher.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(std::io::Error::other("invalid publisher id"));
    }
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = dir.join(format!("{publisher}.json"));
    let tmp = dir.join(format!(".{publisher}.{}.tmp", std::process::id()));
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        use std::io::Write;
        let mut file = options.open(&tmp)?;
        file.write_all(&serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_global_db::remote_mcp_publications::ProjectBinding;

    fn snapshot() -> PublisherSnapshot {
        PublisherSnapshot {
            id: "abc123".into(),
            public_origin: "https://ax.example.com".into(),
            oauth_issuer: "https://issuer.example/".into(),
            config_fingerprint: "fp".into(),
            label: "ax.example.com".into(),
            preserve_label: false,
            clients: None,
            projects: vec![ProjectBinding {
                remote_project_id: "alpha".into(),
                canonical_project_root: "/secret/root".into(),
                project_label: "alpha".into(),
                endpoint_url: "https://ax.example.com/projects/alpha/mcp".into(),
            }],
        }
    }

    #[test]
    fn loopback_origin_only_for_reachable_local_listeners() {
        assert_eq!(
            loopback_origin("127.0.0.1:7081".parse().unwrap()).as_deref(),
            Some("http://127.0.0.1:7081")
        );
        assert_eq!(
            loopback_origin("0.0.0.0:80".parse().unwrap()).as_deref(),
            Some("http://127.0.0.1:80")
        );
        assert_eq!(
            loopback_origin("[::1]:9".parse().unwrap()).as_deref(),
            Some("http://[::1]:9")
        );
        assert_eq!(loopback_origin("10.0.0.5:80".parse().unwrap()), None);
    }

    #[test]
    fn file_has_local_project_urls_and_no_root_and_is_removed_on_drop() {
        let temp = tempfile::tempdir().unwrap();
        let value = contents(
            &snapshot(),
            "http://127.0.0.1:7081",
            std::process::id(),
            7081,
            None,
        );
        let path = write(temp.path(), "abc123", &value).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("/secret/root"));
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            parsed["projects"][0]["localUrl"],
            "http://127.0.0.1:7081/projects/alpha/mcp"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(RuntimeFile {
            path: path.clone(),
            pid: std::process::id(),
            value,
        });
        assert!(!path.exists());
    }

    #[test]
    fn a_startable_server_is_marked_stopped_with_its_start_details() {
        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("remote-mcp.json");
        std::fs::write(&config, "{}").unwrap();
        let launch = Launch {
            config: config.clone(),
            bind: "127.0.0.1".parse().unwrap(),
            socket: None,
        };
        let value = contents(
            &snapshot(),
            "http://127.0.0.1:7081",
            std::process::id(),
            7081,
            Some(&launch),
        );
        assert_eq!(value["start"]["port"], 7081);
        assert_eq!(value["start"]["bind"], "127.0.0.1");
        assert_eq!(
            value["start"]["configPath"],
            json!(config.canonicalize().unwrap())
        );
        let path = write(temp.path(), "abc123", &value).unwrap();
        drop(RuntimeFile {
            path: path.clone(),
            pid: std::process::id(),
            value,
        });
        let stopped: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(stopped["state"], "stopped");
        assert!(stopped["pid"].is_null());
        assert_eq!(stopped["start"]["port"], 7081);
    }

    #[test]
    fn drop_keeps_a_file_another_process_replaced() {
        let temp = tempfile::tempdir().unwrap();
        let path = write(
            temp.path(),
            "abc123",
            &contents(&snapshot(), "http://127.0.0.1:1", 1, 1, None),
        )
        .unwrap();
        drop(RuntimeFile {
            path: path.clone(),
            pid: std::process::id(),
            value: json!({}),
        });
        assert!(path.exists());
    }

    #[test]
    fn rejects_a_publisher_id_that_is_not_a_fingerprint() {
        let temp = tempfile::tempdir().unwrap();
        assert!(write(temp.path(), "../x", &json!({})).is_err());
    }
}

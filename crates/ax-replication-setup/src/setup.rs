//! Setup of a persistent standalone node for one project. No shell, arbitrary
//! config paths or remote-client control. Credentials exist only in memory and
//! the child environment and OS credential store; JSON contains only settings.
//!
//! Who may call these functions is decided by the caller: the Command Center
//! allows only the owner at the machine, the remote MCP server a credential
//! with the right grant.
use crate::{
    credentials::{self as replication_credentials, Credentials},
    server_config::{NodeRole, ProjectRegistration, ServerConfig},
};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    sync::Mutex,
};

const TOKEN_ENV: &str = "AX_COMMAND_CENTER_REPLICATION_TOKEN";
const CONFIG_FILE: &str = "command-center-node.json";
const CONTROL_ENV: &str = "AX_COMMAND_CENTER_NODE_CONTROL";
const RUNTIME_FILE: &str = "command-center-node-runtime.json";

#[derive(Default)]
pub struct ManagedNode {
    child: Option<Child>,
    runtime_file: Option<PathBuf>,
    root: Option<PathBuf>,
    credential: Option<String>,
    control: Option<String>,
    /// The Ax executable to run instead of this process's own. For tests.
    executable: Option<PathBuf>,
    /// Set while a start request enrolls, applies and launches a node. The
    /// long steps run without holding the node state, so status stays responsive.
    setup: Arc<AtomicBool>,
}

impl ManagedNode {
    /// Runs `executable` as the service instead of this process's own executable.
    pub fn with_executable(executable: PathBuf) -> Self {
        Self {
            executable: Some(executable),
            ..Self::default()
        }
    }
    /// True while a start request sets up the node.
    pub fn setting_up(&self) -> bool {
        self.setup.load(Ordering::SeqCst)
    }
    /// Mark setup as running; `None` when another setup already runs.
    fn begin_setup(&self) -> Option<SetupGuard> {
        (!self.setup.swap(true, Ordering::SeqCst)).then(|| SetupGuard(self.setup.clone()))
    }
}
/// Clears the setup flag when the start request finishes or is dropped.
struct SetupGuard(Arc<AtomicBool>);
impl Drop for SetupGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
const SETUP_RUNNING: &str =
    "Replication setup is already running; wait for it to finish and try again";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedNode {
    config: ServerConfig,
    port: u16,
    advertise: Option<String>,
    #[serde(default = "enabled_default")]
    enabled: bool,
}
fn enabled_default() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupRequest {
    role: NodeRole,
    #[serde(default)]
    cluster_id: String,
    #[serde(default)]
    project_id: String,
    primary_url: Option<String>,
    token: Option<String>,
    #[serde(default)]
    port: u16,
    advertise: Option<String>,
}

/// Why a call was refused. The Command Center maps it to an HTTP status.
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusCode {
    FORBIDDEN,
    BAD_REQUEST,
    NOT_FOUND,
    CONFLICT,
    INTERNAL_SERVER_ERROR,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    pub status: StatusCode,
    pub message: String,
}

fn fail(status: StatusCode, message: &str) -> Failure {
    Failure {
        status,
        message: message.to_owned(),
    }
}
fn read_saved(root: &Path) -> Result<Option<SavedNode>, String> {
    let path = root.join(".ax").join(CONFIG_FILE);
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("Cannot read node settings".into()),
        Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 16384 => {
            Err("Unsafe node settings file".into())
        }
        Ok(_) => {
            serde_json::from_slice(&std::fs::read(path).map_err(|_| "Cannot read node settings")?)
                .map(Some)
                .map_err(|_| "Invalid node settings".into())
        }
    }
}
/// The saved settings without anything about this machine: no path, no
/// name of an environment variable, no credential. `None` when not set up.
pub fn saved_summary(root: &Path) -> Result<Option<serde_json::Value>, String> {
    Ok(read_saved(root)?.map(|saved| {
        serde_json::json!({
            "role": saved.config.role,
            "cluster_id": saved.config.cluster_id,
            "node_id": saved.config.node_id,
            "project_id": saved.config.projects.first().map(|p| p.id.clone()),
            "primary_url": saved.config.primary_url,
            "port": saved.port,
            "advertise": saved.advertise,
            "enabled": saved.enabled,
        })
    }))
}

/// True when both credentials come from the environment, so the OS credential
/// store is not used.
pub fn credentials_from_environment() -> bool {
    matches!(
        (std::env::var(TOKEN_ENV), std::env::var(CONTROL_ENV)),
        (Ok(token), Ok(control)) if valid_token(&token) && valid_token(&control)
    )
}

fn write_saved(root: &Path, saved: &SavedNode) -> Result<(), String> {
    let mut file = tempfile::NamedTempFile::new_in(root.join(".ax"))
        .map_err(|_| "Cannot stage node settings")?;
    serde_json::to_writer(&mut file, saved).map_err(|_| "Cannot write node settings")?;
    file.as_file()
        .sync_all()
        .map_err(|_| "Cannot flush node settings")?;
    file.persist(root.join(".ax").join(CONFIG_FILE))
        .map_err(|_| "Cannot save node settings")?;
    Ok(())
}
/// The checks of a request that need nothing from this machine. They run before the
/// credential store is consulted, so bad input gets the same answer on every machine.
pub fn check_request(request: &SetupRequest) -> Result<(), String> {
    if request.port != 0 && request.port < 1024 {
        return Err("Choose a service port between 1024 and 65535".into());
    }
    Ok(())
}
fn validate_request(
    request: &SetupRequest,
    root: &Path,
    node_id: String,
) -> Result<SavedNode, String> {
    check_request(request)?;
    let config = ServerConfig {
        schema_version: 1,
        cluster_id: setup_id(&request.cluster_id, request.role, "cluster"),
        node_id,
        role: request.role,
        primary_url: request.primary_url.clone(),
        projects: vec![ProjectRegistration {
            id: setup_id(&request.project_id, request.role, "project"),
            path: root.to_owned(),
            token_env: TOKEN_ENV.into(),
        }],
    };
    config.validate()?;
    if let Some(url) = request.advertise.as_deref() {
        crate::server_discovery::validate_advertise(&config, url)?;
        let parsed = reqwest::Url::parse(url).map_err(|_| "Invalid advertised address")?;
        if parsed.scheme() == "http" {
            let ip = parsed
                .host_str()
                .ok_or("Missing advertised IP")?
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .map_err(|_| "Select an explicit local interface IP")?;
            if !crate::server_network::addresses()?
                .iter()
                .any(|a| a.address == ip.to_string())
            {
                return Err("Advertised IP is not a local private interface".into());
            }
            if parsed.port_or_known_default() != Some(request.port) {
                return Err("Advertised port must match the local service port".into());
            }
        }
        // Advertised primaries must be usable by the existing trusted-origin policy.
        let mut as_replica = config.clone();
        as_replica.role = NodeRole::Replica;
        as_replica.primary_url = Some(url.to_owned());
        as_replica.validate()?;
    }
    Ok(SavedNode {
        config,
        port: request.port,
        advertise: request.advertise.clone(),
        enabled: true,
    })
}
fn setup_id(value: &str, role: NodeRole, prefix: &str) -> String {
    let value = value.trim();
    if value.is_empty() && role == NodeRole::Primary {
        format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
    } else {
        value.to_owned()
    }
}
fn valid_token(token: &str) -> bool {
    token.len() >= 32
        && token.len() <= 4096
        && token.is_ascii()
        && !token
            .bytes()
            .any(|c| c.is_ascii_whitespace() || c.is_ascii_control())
}
/// The Ax executable the service runs as: this process, when it is `ax`.
pub fn executable() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|_| "Cannot locate Ax executable")?;
    if exe.file_stem().and_then(|v| v.to_str()) != Some("ax") {
        return Err("Node setup requires Command Center started by the Ax CLI".into());
    }
    Ok(exe)
}
fn runtime_config(root: &Path, config: &ServerConfig) -> Result<PathBuf, String> {
    let mut file = tempfile::NamedTempFile::new_in(root.join(".ax"))
        .map_err(|_| "Cannot stage runtime configuration")?;
    serde_json::to_writer(&mut file, config).map_err(|_| "Cannot write runtime configuration")?;
    let path = root.join(".ax").join(RUNTIME_FILE);
    file.persist(&path)
        .map_err(|_| "Cannot save runtime configuration")?;
    Ok(path)
}

fn operation_lock(root: &Path) -> Result<std::fs::File, String> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".ax/command-center-node.lock"))
        .map_err(|_| "Cannot open replication lock")?;
    file.try_lock_exclusive()
        .map_err(|_| "Replication is being changed by another Ax process; retry shortly")?;
    Ok(file)
}

async fn stored_credentials(root: &Path, node: &str) -> Result<Credentials, String> {
    if let (Ok(token), Ok(control)) = (std::env::var(TOKEN_ENV), std::env::var(CONTROL_ENV)) {
        if valid_token(&token) && valid_token(&control) {
            return Ok(Credentials { token, control });
        }
    }
    let root = root.to_owned();
    let node = node.to_owned();
    tokio::task::spawn_blocking(move || replication_credentials::load(&root, &node))
        .await
        .map_err(|_| "Cannot access replication credential store")?
}

async fn save_credentials(
    root: &Path,
    node: &str,
    credentials: &Credentials,
) -> Result<Option<Option<Credentials>>, String> {
    if std::env::var(TOKEN_ENV).ok().as_deref() == Some(&credentials.token)
        && std::env::var(CONTROL_ENV).ok().as_deref() == Some(&credentials.control)
    {
        return Ok(None);
    }
    let root = root.to_owned();
    let node = node.to_owned();
    let credentials = credentials.clone();
    tokio::task::spawn_blocking(move || {
        replication_credentials::replace(&root, &node, &credentials)
    })
    .await
    .map_err(|_| "Cannot access replication credential store")?
    .map(Some)
}

fn local_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(500))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Cannot create node control client".into())
}

async fn service_running(saved: &SavedNode, credentials: &Credentials) -> bool {
    let Ok(client) = local_client() else {
        return false;
    };
    let Ok(response) = client
        .post(format!("http://127.0.0.1:{}/managed/status", saved.port))
        .bearer_auth(&credentials.control)
        .send()
        .await
    else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    let Ok(body) = response.json::<serde_json::Value>().await else {
        return false;
    };
    body["node_id"].as_str() == Some(&saved.config.node_id)
        && body["cluster_id"].as_str() == Some(&saved.config.cluster_id)
}

fn bind_address(saved: &SavedNode) -> std::net::SocketAddr {
    let ip = saved
        .advertise
        .as_deref()
        .and_then(|url| reqwest::Url::parse(url).ok())
        .filter(|url| url.scheme() == "http")
        .and_then(|url| {
            url.host_str()
                .and_then(|h| h.trim_matches(['[', ']']).parse().ok())
        })
        .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
    std::net::SocketAddr::new(ip, saved.port)
}
/// Pair this node with the Primary. The first pairing stores the node's own
/// credential under `~/.ax/server/node-credentials/` (mode 0600); the managed
/// node sends only that credential on replication requests.
///
/// A setup that fails after this returns drops the returned [`Pairing`].
/// For a new node id (`fresh_node`: no saved settings name it) that removes
/// the credential this pairing created, since nothing would ever use it; the
/// Primary still lists the node and an administrator can block it there.
/// For a node id saved settings already name, the credential is kept: the
/// Primary holds it as live for that id, and the next attempt presents it.
/// A credential the node already held is always kept.
async fn enroll(
    request: &mut SetupRequest,
    node: &str,
    token: &str,
    fresh_node: bool,
) -> Result<Pairing, String> {
    let home = ax_utils::paths::home_dir().ok_or("cannot locate the home directory")?;
    enroll_in(&home, request, node, token, fresh_node).await
}

/// A node credential stored by a setup attempt that has not completed yet.
#[must_use]
#[derive(Debug)]
struct Pairing {
    /// Home, Primary and node of a credential this attempt created; `None`
    /// once the setup completed or when the node already had a credential.
    created: Option<(PathBuf, String, String)>,
}

impl Pairing {
    /// The setup completed: keep the credential.
    fn keep(mut self) {
        self.created = None;
    }
}

impl Drop for Pairing {
    fn drop(&mut self) {
        if let Some((home, primary, node)) = self.created.take() {
            if let Err(error) = crate::server_node_credential::remove_in(&home, &primary, &node) {
                tracing::warn!("cannot remove the credential of a failed node setup: {error}");
            }
        }
    }
}

/// [`enroll`] with the credential stored under an explicit home directory.
async fn enroll_in(
    home: &Path,
    request: &mut SetupRequest,
    node: &str,
    token: &str,
    fresh_node: bool,
) -> Result<Pairing, String> {
    let origin = request.primary_url.clone().ok_or("Enter the Primary URL")?;
    let had_credential = matches!(
        crate::server_node_credential::load_in(home, &origin, node),
        Ok(Some(_))
    );
    // Armed before pairing, so every failure below also removes what it
    // stored. Only for a node id no saved settings name: for a reused id the
    // Primary holds the issued credential as live, so it must stay to let the
    // next attempt present it instead of failing with "already paired".
    let pairing = Pairing {
        created: (fresh_node && !had_credential)
            .then(|| (home.to_owned(), origin.clone(), node.to_owned())),
    };
    let origin = origin.as_str();
    let body = crate::server_node_credential::enroll_in(home, origin, node, token).await?;
    if body["protocol_version"] != 3 {
        let version = body["ax_version"]
            .as_str()
            .filter(|v| {
                v.len() <= 64
                    && v.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b".-+_".contains(&c))
            })
            .unwrap_or("unknown");
        return Err(format!("Primary Ax {version} uses replication protocol {}; local Ax {} requires protocol 3. Update the older node and reconnect. Existing local data and settings were preserved.",body["protocol_version"].as_u64().map(|n|n.to_string()).unwrap_or_else(||"unknown".into()),env!("CARGO_PKG_VERSION")));
    }
    let cluster = body["cluster_id"]
        .as_str()
        .ok_or("Primary did not return a cluster ID")?;
    if !request.cluster_id.is_empty() && request.cluster_id != cluster {
        return Err("Primary cluster differs from the selected node".into());
    }
    request.cluster_id = cluster.into();
    let ids: Vec<_> = body["project_ids"]
        .as_array()
        .ok_or("Primary did not return project IDs")?
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    if request.project_id.is_empty() {
        if ids.len() != 1 {
            return Err(
                "Primary has multiple projects; select its project ID in Advanced options".into(),
            );
        }
        request.project_id = ids[0].into();
    }
    if !ids.contains(&request.project_id.as_str()) {
        return Err("Project is not authorized by this shared key".into());
    }
    Ok(pairing)
}
pub async fn interfaces() -> Result<serde_json::Value, Failure> {
    match crate::server_network::addresses() {
        Ok(addresses) => Ok(serde_json::json!({"interfaces":addresses})),
        Err(error) => Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error)),
    }
}

fn node_command(
    root: &Path,
    saved: &SavedNode,
    credentials: &Credentials,
    exe: &Path,
) -> Result<Command, String> {
    let runtime = runtime_config(root, &saved.config)?;
    let mut command = Command::new(exe);
    command
        .args(["server", "run", "--config"])
        .arg(runtime)
        .args([
            "--bind",
            &bind_address(saved).to_string(),
            "--push-port",
            "0",
            "--managed",
            "--discovery-port",
            "9071",
            "--advertise",
        ])
        .arg(
            saved
                .advertise
                .clone()
                .unwrap_or_else(|| format!("http://127.0.0.1:{}", saved.port)),
        )
        .env(TOKEN_ENV, &credentials.token)
        .env(CONTROL_ENV, &credentials.control)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(false);
    // Closing a terminal or refreshing MCP must not deliver its shutdown signal
    // or retain its protocol pipes in the persistent replication service.
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(0x0000_0008 | 0x0000_0200); // Detached, new process group.
    if !bind_address(saved).ip().is_loopback() {
        command.arg("--allow-private-http");
    }
    if saved.config.role == NodeRole::Replica {
        command.arg("--auto-apply-memories");
    }
    Ok(command)
}

async fn wait_ready(child: &mut Child, saved: &SavedNode, credentials: &Credentials) -> bool {
    for _ in 0..40 {
        if child.try_wait().ok().flatten().is_some() {
            return false;
        }
        if service_running(saved, credentials).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

/// Reuse or start the saved service when web/MCP starts. Child lifetime is
/// independent of IDE refreshes, with authenticated local stop from Settings.
pub async fn auto_start(root: &Path) -> Result<(), String> {
    auto_start_with(root, None).await
}

/// `auto_start`, running `executable` when one is given. For tests.
pub async fn auto_start_with(root: &Path, executable: Option<&Path>) -> Result<(), String> {
    let Some(saved) = read_saved(root)? else {
        return Ok(());
    };
    saved.config.validate()?;
    if !saved.enabled {
        return Ok(());
    }
    let _lock = operation_lock(root)?;
    let credentials = stored_credentials(root, &saved.config.node_id).await?;
    if service_running(&saved, &credentials).await {
        return Ok(());
    }
    let probe = tokio::net::TcpListener::bind(("127.0.0.1", saved.port))
        .await
        .map_err(|_| "Replication service port is already in use")?;
    let exe = match executable {
        Some(path) => path.to_owned(),
        None => self::executable()?,
    };
    let mut command = node_command(root, &saved, &credentials, &exe)?;
    drop(probe);
    let mut child = command
        .spawn()
        .map_err(|_| "Cannot automatically start replication service")?;
    if !wait_ready(&mut child, &saved, &credentials).await {
        // This is the child we just spawned; no unrelated service is stopped.
        let _ = child.kill().await;
        return Err("Replication service did not start; saved configuration was preserved".into());
    }
    Ok(())
}
async fn running(node: &mut ManagedNode) -> bool {
    if let Some(child) = &mut node.child {
        match child.try_wait() {
            Ok(None) => return true,
            _ => {
                node.child = None;
                node.root = None;
                node.runtime_file = None;
                node.credential = None;
                node.control = None;
            }
        }
    }
    false
}

/// `pool` is the project's graph database, `access` the machine's access database.
/// The node state is held only for a short check, so status answers while a
/// start request sets up the node.
pub async fn status(
    project: &Path,
    pool: &sqlx::SqlitePool,
    access: &sqlx::SqlitePool,
    managed: &Mutex<ManagedNode>,
) -> Result<serde_json::Value, Failure> {
    let root = project.to_owned();
    let pool = pool.clone();
    let counts: (i64,i64,i64) = match sqlx::query_as("SELECT (SELECT COUNT(*) FROM memories),(SELECT COUNT(*) FROM policy_rules),(SELECT COUNT(*) FROM policy_skills)").fetch_one(&pool).await {
        Ok(counts)=>counts, Err(_)=>return Err(fail(StatusCode::INTERNAL_SERVER_ERROR,"Cannot verify existing project data")),
    };
    let (owned_active, managed_root, setting_up) = {
        let mut managed = managed.lock().await;
        let owned_active = running(&mut managed).await;
        (owned_active, managed.root.clone(), managed.setting_up())
    };
    let saved = match read_saved(&root) {
        Ok(saved) => saved,
        Err(error) => return Err(fail(StatusCode::BAD_REQUEST, &error)),
    };
    let mut runtime_error = None;
    let external_active = if let Some(saved) = &saved {
        match stored_credentials(&root, &saved.config.node_id).await {
            Ok(credentials) => service_running(saved, &credentials).await,
            Err(error) => {
                runtime_error = Some(error);
                false
            }
        }
    } else {
        false
    };
    let active = external_active || (owned_active && managed_root.as_ref() == Some(&root));
    let active_project = active;
    let sync = saved.as_ref().and_then(|node| {
        if node.config.validate().is_err() {
            return None;
        }
        let path = root
            .join(".ax/server/sync-status")
            .join(&node.config.cluster_id)
            .join(format!("{}.json", node.config.projects.first()?.id));
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 32768 {
            return None;
        }
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).ok()?).ok()
    });
    let sync_status = sync
        .as_ref()
        .and_then(|v| v.get("status"))
        .and_then(|v| v.as_str());
    let review = sync_status.is_some_and(|s| s.contains("review_required"));
    let failed = sync_status == Some("failed");
    let dataset_counts = match ax_db::replication::counts(&pool).await {
        Ok(counts) => counts,
        Err(_) => {
            return Err(fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Cannot verify replicated datasets",
            ))
        }
    };
    let access_db = access.clone();
    // A hand-edited settings file can list no project; it then has no replicas.
    let project = saved
        .as_ref()
        .and_then(|saved| saved.config.projects.first());
    let active_replicas: i64 = if let Some(project) = project {
        sqlx::query_scalar("SELECT COUNT(DISTINCT n.id) FROM replication_nodes n JOIN node_project_access a ON a.node_id=n.id WHERE a.project_id=? AND n.role='replica' AND n.trust_state='trusted' AND n.last_seen_at>=datetime('now','-120 seconds')").bind(&project.id).fetch_one(&access_db).await.unwrap_or(0)
    } else {
        0
    };
    Ok(
        serde_json::json!({"settings":saved,"running":active,"active_project":active_project,"active_replicas":active_replicas,"sync":sync,"runtime_error":runtime_error,"setting_up":setting_up,"datasets":dataset_counts,"safety":{"mode":"preserve_and_exchange","memories":counts.0,"rules":counts.1,"skills":counts.2,"review_required":review,"sync_failed":failed}}),
    )
}

pub async fn start(
    project: &Path,
    managed: &Mutex<ManagedNode>,
    mut request: SetupRequest,
) -> Result<serde_json::Value, Failure> {
    let root = project.to_owned();
    // Only a short check runs under the node state lock. Enrollment, the
    // Primary snapshot apply and the launch run without it, guarded by the
    // setup flag and the cross-process operation lock.
    let (_setup, test_executable) = {
        let mut managed = managed.lock().await;
        let Some(setup) = managed.begin_setup() else {
            return Err(fail(StatusCode::CONFLICT, SETUP_RUNNING));
        };
        if running(&mut managed).await && managed.root.as_ref() == Some(&root) {
            return Err(fail(
                StatusCode::CONFLICT,
                "Stop the running managed node before changing its role or Primary",
            ));
        }
        (setup, managed.executable.clone())
    };
    let _lock = match operation_lock(&root) {
        Ok(lock) => lock,
        Err(error) => return Err(fail(StatusCode::CONFLICT, &error)),
    };
    let previous = match read_saved(&root) {
        Ok(v) => v,
        Err(e) => return Err(fail(StatusCode::BAD_REQUEST, &e)),
    };
    let node_id = previous
        .as_ref()
        .map(|v| v.config.node_id.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let old_credentials = stored_credentials(&root, &node_id).await.ok();
    if previous
        .as_ref()
        .is_some_and(|old| old.config.node_id == node_id)
    {
        if let (Some(old), Some(credentials)) = (&previous, &old_credentials) {
            if service_running(old, credentials).await {
                return Err(fail(
                    StatusCode::CONFLICT,
                    "Stop the running managed service before changing configuration",
                ));
            }
        }
    }
    let supplied = request.token.as_deref().filter(|v| !v.is_empty());
    let inherited = old_credentials
        .as_ref()
        .map(|c| c.token.clone())
        .or_else(|| std::env::var(TOKEN_ENV).ok());
    let generated = supplied.is_none()
        && inherited.is_none()
        && previous.is_none()
        && request.role == NodeRole::Primary;
    let token = if generated {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    } else {
        supplied
            .map(str::to_owned)
            .or(inherited)
            .unwrap_or_default()
    };
    let credentials = Credentials {
        token: token.clone(),
        control: old_credentials
            .as_ref()
            .map(|c| c.control.clone())
            .unwrap_or_else(|| {
                format!(
                    "{}{}",
                    uuid::Uuid::new_v4().simple(),
                    uuid::Uuid::new_v4().simple()
                )
            }),
    };
    if !valid_token(&token) {
        return Err(fail(StatusCode::BAD_REQUEST, "Enter the project's replication credential (32–4096 ASCII characters). Saved settings never store this credential."));
    }
    // Every early return below drops `pairing`, which removes a credential
    // this attempt created; it is kept only once the settings are saved.
    let pairing = if request.role == NodeRole::Replica {
        match enroll(&mut request, &node_id, &token, previous.is_none()).await {
            Ok(pairing) => Some(pairing),
            Err(error) => return Err(fail(StatusCode::BAD_REQUEST, &error)),
        }
    } else {
        None
    };
    let mut saved = match validate_request(&request, &root, node_id) {
        Ok(saved) => saved,
        Err(error) => return Err(fail(StatusCode::BAD_REQUEST, &error)),
    };
    let exe = match test_executable.map_or_else(executable, Ok) {
        Ok(v) => v,
        Err(e) => return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &e)),
    };
    // Do not terminate a separate CLI service or hijack an occupied port.
    let probe = match tokio::net::TcpListener::bind(("127.0.0.1", request.port)).await {
        Ok(v) => v,
        Err(_) => {
            return Err(fail(
                StatusCode::CONFLICT,
                "Service port is already in use; stop that service or choose another port",
            ))
        }
    };
    saved.port = match probe.local_addr() {
        Ok(address) => address.port(),
        Err(_) => {
            return Err(fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Cannot allocate local port",
            ))
        }
    };
    if let Some(advertise) = saved.advertise.as_mut() {
        if let Ok(mut url) = reqwest::Url::parse(advertise) {
            if url.scheme() == "http" && url.port() == Some(0) {
                let _ = url.set_port(Some(saved.port));
                *advertise = url.to_string();
            }
        }
    }
    let file = match runtime_config(&root, &saved.config) {
        Ok(v) => v,
        Err(e) => return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &e)),
    };
    // Authenticate a proposed Primary and stage its verified snapshot before
    // changing persisted intent. This uses the existing bounded no-redirect protocol.
    if request.role == NodeRole::Replica {
        let sync = tokio::time::timeout(
            Duration::from_secs(600),
            Command::new(&exe)
                .args(["server", "apply", "--config"])
                .arg(&file)
                .env(TOKEN_ENV, &token)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .status(),
        )
        .await;
        if !matches!(sync, Ok(Ok(result)) if result.success()) {
            return Err(fail(StatusCode::BAD_REQUEST, "Primary connection failed. Check its URL, cluster, project ID and replication credential; both nodes must support preserve-and-exchange. Existing local data and previous settings were kept."));
        }
    }
    let mut command = match node_command(&root, &saved, &credentials, &exe) {
        Ok(command) => command,
        Err(error) => return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error)),
    };
    drop(probe);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => {
            return Err(fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Cannot start standalone Ax",
            ))
        }
    };
    let ready = wait_ready(&mut child, &saved, &credentials).await;
    if !ready {
        let _ = child.kill().await;
        return Err(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Node did not start. Check the port and Ax installation. Previous settings were kept.",
        ));
    }
    let previous_store = match save_credentials(&root, &saved.config.node_id, &credentials).await {
        Ok(previous) => previous,
        Err(error) => {
            let _ = child.kill().await; // Only the child spawned by this request is stopped.
            return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error));
        }
    };
    // Keep the non-secret config alive for the replica's periodic reads.
    // It is replaced atomically only after the process has stopped.
    if let Err(e) = write_saved(&root, &saved) {
        let _ = child.kill().await;
        if let Some(previous_store) = previous_store {
            let credential_root = root.clone();
            let node = saved.config.node_id.clone();
            let rollback = tokio::task::spawn_blocking(move || match previous_store {
                Some(old) => replication_credentials::save(&credential_root, &node, &old),
                None => replication_credentials::remove(&credential_root, &node),
            })
            .await;
            if !matches!(rollback, Ok(Ok(()))) {
                return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, "Cannot save settings or restore the previous credential; reconnect before restarting replication"));
            }
        }
        return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &e));
    }
    if let Some(pairing) = pairing {
        pairing.keep();
    }
    // Keep a handle for immediate shutdown; the service survives web/MCP exit.
    let mut managed = managed.lock().await;
    managed.child = Some(child);
    managed.root = Some(root);
    managed.credential = Some(token.clone());
    managed.control = Some(credentials.control);
    // Periodic polling needs the runtime file for the child's whole lifetime.
    managed_runtime(&mut managed, file);
    Ok(
        serde_json::json!({"started":true,"credential":if generated {Some(serde_json::json!({"token":token}))} else {None}}),
    )
}

fn managed_runtime(node: &mut ManagedNode, file: PathBuf) {
    node.runtime_file = Some(file);
}

pub async fn stop(
    project: &Path,
    managed: &Mutex<ManagedNode>,
) -> Result<serde_json::Value, Failure> {
    let root = project.to_owned();
    if managed.lock().await.setting_up() {
        return Err(fail(StatusCode::CONFLICT, SETUP_RUNNING));
    }
    let _lock = match operation_lock(&root) {
        Ok(lock) => lock,
        Err(error) => return Err(fail(StatusCode::CONFLICT, &error)),
    };
    let mut managed = managed.lock().await;
    if let Err(error) = stop_service(&root, &mut managed).await {
        return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error));
    }
    if let Ok(Some(mut saved)) = read_saved(&root) {
        saved.enabled = false;
        if let Err(error) = write_saved(&root, &saved) {
            return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error));
        }
    }
    Ok(serde_json::json!({"stopped":true}))
}

async fn stop_service(root: &Path, managed: &mut ManagedNode) -> Result<(), String> {
    if let Some(saved) = read_saved(root)? {
        if let Ok(credentials) = stored_credentials(root, &saved.config.node_id).await {
            if service_running(&saved, &credentials).await {
                let response = local_client()?
                    .post(format!("http://127.0.0.1:{}/managed/stop", saved.port))
                    .bearer_auth(&credentials.control)
                    .send()
                    .await
                    .map_err(|_| "Cannot stop managed service")?;
                if !response.status().is_success() {
                    return Err("Managed service refused shutdown".into());
                }
                for _ in 0..50 {
                    if !service_running(&saved, &credentials).await {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                if service_running(&saved, &credentials).await {
                    return Err("Managed service is still stopping; retry shortly".into());
                }
            }
        }
    }
    if managed.root.as_deref() == Some(root) {
        stop_child(managed).await?;
    }
    if let Some(saved) = read_saved(root)? {
        // Do not remove intent while an unauthenticated or still-stopping service
        // occupies this port. In particular, never kill an unrelated CLI service.
        let probe = tokio::net::TcpListener::bind(("127.0.0.1", saved.port)).await
            .map_err(|_| "Service port remains occupied; unlock the credential store or stop that service before removing configuration")?;
        drop(probe);
    }
    Ok(())
}

async fn stop_child(managed: &mut ManagedNode) -> Result<(), String> {
    if let Some(mut child) = managed.child.take() {
        if child.kill().await.is_err() && child.try_wait().ok().flatten().is_none() {
            managed.child = Some(child);
            return Err("Cannot stop managed node".into());
        }
    }
    managed.root = None;
    managed.runtime_file = None;
    managed.credential = None;
    managed.control = None;
    Ok(())
}

pub async fn credential(project: &Path) -> Result<serde_json::Value, Failure> {
    let root = project.to_owned();
    let saved = match read_saved(&root) {
        Ok(Some(saved)) => saved,
        _ => {
            return Err(fail(
                StatusCode::NOT_FOUND,
                "No local replication configuration",
            ))
        }
    };
    match stored_credentials(&root, &saved.config.node_id).await {
        Ok(credentials) => Ok(serde_json::json!({"token":credentials.token})),
        Err(error) => Err(fail(StatusCode::CONFLICT, &error)),
    }
}

fn remove_saved(root: &Path) -> Result<(), String> {
    // Apply the same file/symlink bounds as configuration reads before deletion.
    if read_saved(root)?.is_some() {
        std::fs::remove_file(root.join(".ax").join(CONFIG_FILE))
            .map_err(|_| "Cannot remove local replication configuration")?;
        let runtime = root.join(".ax").join(RUNTIME_FILE);
        if runtime.is_file() {
            std::fs::remove_file(runtime).map_err(|_| "Cannot remove runtime configuration")?;
        }
    }
    Ok(())
}

/// `access` is the machine's access database, or why it could not be opened;
/// it is needed only when there is saved configuration.
pub async fn remove(
    project: &Path,
    access: Result<sqlx::SqlitePool, String>,
    managed: &Mutex<ManagedNode>,
) -> Result<serde_json::Value, Failure> {
    let root = project.to_owned();
    if managed.lock().await.setting_up() {
        return Err(fail(StatusCode::CONFLICT, SETUP_RUNNING));
    }
    let _lock = match operation_lock(&root) {
        Ok(lock) => lock,
        Err(error) => return Err(fail(StatusCode::CONFLICT, &error)),
    };
    let saved = match read_saved(&root) {
        Ok(saved) => saved,
        Err(error) => return Err(fail(StatusCode::BAD_REQUEST, &error)),
    };
    let mut managed = managed.lock().await;
    if let Err(error) = stop_service(&root, &mut managed).await {
        return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error));
    }
    if let Some(saved) = saved {
        if let Err(error) = sqlx::query("DELETE FROM local_replication_status WHERE node_id=?")
            .bind(&saved.config.node_id)
            .execute(&match access {
                Ok(pool) => pool,
                Err(error) => return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error)),
            })
            .await
        {
            return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()));
        }
        if let Some(primary) = saved.config.primary_url.as_deref() {
            if let Err(error) =
                crate::server_node_credential::remove(primary, &saved.config.node_id)
            {
                return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error));
            }
        }
        let env_credentials =
            std::env::var(TOKEN_ENV).is_ok() && std::env::var(CONTROL_ENV).is_ok();
        if !env_credentials {
            let node = saved.config.node_id;
            let credential_root = root.clone();
            match tokio::task::spawn_blocking(move || {
                replication_credentials::remove(&credential_root, &node)
            })
            .await
            {
                Ok(Ok(())) => {}
                _ => {
                    return Err(fail(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "Cannot remove stored replication credential; configuration was kept",
                    ))
                }
            }
        }
    }
    if let Err(error) = remove_saved(&root) {
        return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, &error));
    }
    Ok(serde_json::json!({"removed":true}))
}

#[derive(Deserialize)]
pub struct DiscoveryRequest {
    #[serde(default)]
    cluster_id: String,
}
pub async fn discover(
    project: &Path,
    request: DiscoveryRequest,
) -> Result<serde_json::Value, Failure> {
    let root = project.to_owned();
    let config = ServerConfig {
        schema_version: 1,
        cluster_id: request.cluster_id,
        node_id: uuid::Uuid::new_v4().to_string(),
        role: NodeRole::Primary,
        primary_url: None,
        projects: vec![ProjectRegistration {
            id: "discovery".into(),
            path: root,
            token_env: TOKEN_ENV.into(),
        }],
    };
    // A blank filter discovers every available cluster; it never grants trust.
    let mut validation = config.clone();
    if validation.cluster_id.is_empty() {
        validation.cluster_id = "discovery".into();
    }
    if let Err(e) = validation.validate() {
        return Err(fail(StatusCode::BAD_REQUEST, &e));
    }
    match crate::server_discovery::discover_candidates(&config, 9071, 12).await {
        Ok(result) => Ok(result),
        Err(_) => Err(fail(StatusCode::CONFLICT, "LAN discovery unavailable (UDP 9071 may be in use). You can enter the Primary URL directly.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(role: NodeRole) -> SetupRequest {
        SetupRequest {
            role,
            cluster_id: "team".into(),
            project_id: "project".into(),
            primary_url: None,
            token: None,
            port: 9070,
            advertise: None,
        }
    }
    #[test]
    fn pairing_requires_an_explicit_safe_origin_and_initialized_current_project() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".ax")).unwrap();
        let mut req = request(NodeRole::Replica);
        assert!(validate_request(&req, dir.path(), "node".into()).is_err());
        req.primary_url = Some("https://primary.example.com".into());
        assert!(validate_request(&req, dir.path(), "node".into()).is_ok());
        for origin in [
            "http://example.com",
            "https://user:secret@example.com",
            "https://example.com/path",
        ] {
            req.primary_url = Some(origin.into());
            assert!(validate_request(&req, dir.path(), "node".into()).is_err());
        }
    }
    #[test]
    fn durable_configuration_preserves_identity_without_credentials() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".ax")).unwrap();
        let saved = validate_request(
            &request(NodeRole::Primary),
            dir.path(),
            "stable-node".into(),
        )
        .unwrap();
        write_saved(dir.path(), &saved).unwrap();
        let again = read_saved(dir.path()).unwrap().unwrap();
        assert_eq!(again.config.node_id, "stable-node");
        let text = std::fs::read_to_string(dir.path().join(".ax").join(CONFIG_FILE)).unwrap();
        assert!(!text.contains("credential"));
        assert!(text.contains(TOKEN_ENV));
    }
    #[test]
    fn credentials_are_bounded_and_no_control_characters_reach_the_environment() {
        assert!(valid_token(&"a".repeat(32)));
        assert!(!valid_token("short"));
        assert!(!valid_token(&format!("{}\0", "a".repeat(32))));
        assert!(!valid_token(&"a".repeat(4097)));
    }
    #[test]
    fn empty_primary_ids_are_generated_but_replicas_require_existing_ids() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".ax")).unwrap();
        let mut req = request(NodeRole::Primary);
        req.cluster_id = " ".into();
        req.project_id.clear();
        let saved = validate_request(&req, dir.path(), "node".into()).unwrap();
        assert!(saved.config.cluster_id.starts_with("cluster_"));
        assert!(saved.config.projects[0].id.starts_with("project_"));
        assert!(saved.config.validate().is_ok());
        req.role = NodeRole::Replica;
        req.primary_url = Some("https://primary.example.com".into());
        assert!(validate_request(&req, dir.path(), "node".into()).is_err());
    }
    #[test]
    fn removing_configuration_preserves_project_data_and_allows_setup_again() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join(".ax");
        std::fs::create_dir(&data).unwrap();
        std::fs::write(data.join("ax.db"), b"existing project data").unwrap();
        let saved =
            validate_request(&request(NodeRole::Primary), dir.path(), "node".into()).unwrap();
        write_saved(dir.path(), &saved).unwrap();
        runtime_config(dir.path(), &saved.config).unwrap();
        remove_saved(dir.path()).unwrap();
        remove_saved(dir.path()).unwrap();
        assert!(read_saved(dir.path()).unwrap().is_none());
        assert_eq!(
            std::fs::read(data.join("ax.db")).unwrap(),
            b"existing project data"
        );
        assert!(!data.join(RUNTIME_FILE).exists());
    }
    #[test]
    fn concurrent_node_start_or_removal_is_serialized_across_processes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".ax")).unwrap();
        let first = operation_lock(dir.path()).unwrap();
        assert!(operation_lock(dir.path()).is_err());
        drop(first);
        assert!(operation_lock(dir.path()).is_ok());
    }
    /// A Primary that pairs any node, issuing a new credential, for a cluster
    /// with two projects.
    async fn pairing_primary() -> String {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = axum::Router::new().route(
            "/v1/enrollment",
            axum::routing::post(|| async {
                axum::Json(serde_json::json!({
                    "protocol_version": 3,
                    "cluster_id": "team",
                    "project_ids": ["one", "two"],
                    "node_credential": format!("axn_{}", "c".repeat(64)),
                }))
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://127.0.0.1:{port}")
    }
    fn replica_request(primary: &str, project: &str) -> SetupRequest {
        SetupRequest {
            role: NodeRole::Replica,
            cluster_id: String::new(),
            project_id: project.into(),
            primary_url: Some(primary.into()),
            token: None,
            port: 0,
            advertise: None,
        }
    }
    /// A setup that pairs and then fails leaves no credential file behind
    /// for a node id that no saved settings name.
    #[tokio::test]
    async fn a_failed_setup_does_not_keep_the_credential_it_paired() {
        let home = tempfile::tempdir().unwrap();
        let primary = pairing_primary().await;
        let token = "k".repeat(48);
        let stored = |node: &str| {
            crate::server_node_credential::load_in(home.path(), &primary, node).unwrap()
        };
        // Paired, but the Primary's projects need a choice: the attempt fails.
        let mut request = replica_request(&primary, "");
        let error = enroll_in(home.path(), &mut request, "first", &token, true)
            .await
            .unwrap_err();
        assert!(error.contains("multiple projects"), "{error}");
        assert_eq!(stored("first"), None);
        // Paired, and a later setup step fails: dropping the pairing removes it.
        let mut request = replica_request(&primary, "one");
        let pairing = enroll_in(home.path(), &mut request, "second", &token, true)
            .await
            .unwrap();
        assert!(stored("second").is_some());
        drop(pairing);
        assert_eq!(stored("second"), None);
        // A completed setup keeps its credential.
        let mut request = replica_request(&primary, "one");
        enroll_in(home.path(), &mut request, "third", &token, true)
            .await
            .unwrap()
            .keep();
        let kept = stored("third").unwrap();
        // A node that already held a credential keeps it when a new attempt fails.
        let mut request = replica_request(&primary, "");
        assert!(enroll_in(home.path(), &mut request, "third", &token, true)
            .await
            .is_err());
        assert_eq!(stored("third"), Some(kept));
    }
    /// A node id that saved settings already name keeps the credential a
    /// failed attempt paired: the Primary holds it as live for that id, so
    /// removing it would make every retry fail with "already paired".
    #[tokio::test]
    async fn a_failed_setup_keeps_the_credential_of_a_reused_node_id() {
        let home = tempfile::tempdir().unwrap();
        let primary = pairing_primary().await;
        let token = "k".repeat(48);
        let mut request = replica_request(&primary, "one");
        let pairing = enroll_in(home.path(), &mut request, "saved-node", &token, false)
            .await
            .unwrap();
        drop(pairing);
        assert!(
            crate::server_node_credential::load_in(home.path(), &primary, "saved-node")
                .unwrap()
                .is_some(),
            "the issued credential must survive a failed setup of a reused node id"
        );
    }
    /// A Primary that answers enrollment only after a delay, to keep setup busy.
    async fn slow_primary() -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buffer = [0u8; 4096];
                    let _ = stream.read(&mut buffer).await;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                        )
                        .await;
                });
            }
        });
        port
    }
    #[tokio::test]
    async fn a_running_setup_does_not_hold_the_node_state_and_rejects_a_second_start() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".ax")).unwrap();
        let root = dir.path().to_path_buf();
        let managed = Arc::new(Mutex::new(ManagedNode::default()));
        let primary = slow_primary().await;
        let replica = move || SetupRequest {
            role: NodeRole::Replica,
            cluster_id: String::new(),
            project_id: String::new(),
            primary_url: Some(format!("http://127.0.0.1:{primary}/")),
            token: Some("r".repeat(40)),
            port: 0,
            advertise: None,
        };
        let first = tokio::spawn({
            let (root, managed) = (root.clone(), managed.clone());
            async move { start(&root, &managed, replica()).await }
        });
        tokio::time::sleep(Duration::from_millis(400)).await;
        {
            let node = managed
                .try_lock()
                .expect("setup must not hold the node state while it waits on the Primary");
            assert!(node.setting_up());
        }
        let second = start(&root, &managed, replica()).await.unwrap_err();
        assert_eq!(second.status, StatusCode::CONFLICT);
        assert!(second.message.contains("setup is already running"));
        let stopped = stop(&root, &managed).await.unwrap_err();
        assert_eq!(stopped.status, StatusCode::CONFLICT);
        assert_eq!(
            first.await.unwrap().unwrap_err().status,
            StatusCode::BAD_REQUEST
        );
        assert!(!managed.try_lock().unwrap().setting_up());
    }
}

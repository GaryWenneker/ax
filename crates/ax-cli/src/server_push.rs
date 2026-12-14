//! Authenticated LAN UDP notification protocol for standalone Ax.
//!
//! Replica -> primary: signed REGISTER heartbeats (node, project and socket).
//! Primary -> replica: signed CHANGE hints containing only the new revision.
//! A hint causes an authenticated HTTPS pull. UDP never transports Ax data.
//! Both directions are signed with the replica's push key, derived from the
//! credential it got when it paired; the shared project key signs nothing.
//! The primary listens on its HTTP bind address only. Every UDP message is
//! size-bounded and short-lived, and a nonce is accepted once. No automatic leader
//! election, no change to export/share settings and no unauthenticated peers.

use crate::{
    server_config::{NodeRole, ServerConfig},
    server_replica, server_snapshot,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::{net::UdpSocket, sync::Mutex};

const MAX_MESSAGE_BYTES: usize = 700;
const REGISTRATION_LIFETIME_SECS: u64 = 45;
const CLOCK_SKEW_SECS: u64 = 90;
const HEARTBEAT_SECS: u64 = 10;
const CHANGE_CHECK_SECS: u64 = 3;
const MAX_REGISTERED_NODES: usize = 256;
/// How long the primary reuses its snapshot of paired nodes' push keys. A
/// revoked credential's heartbeats stop being accepted at the latest this
/// much later, and a newly paired node registers at the latest this much later.
const PUSH_KEY_TTL_SECS: u64 = 5;
/// Most (node, project) pairs the push-key snapshot holds.
const MAX_CACHED_PUSH_KEYS: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Datagram {
    version: u32,
    kind: String,
    cluster_id: String,
    node_id: String,
    project_id: String,
    timestamp: u64,
    nonce: String,
    revision: Option<String>,
    signature: String,
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn sign(message: &Datagram, token: &str) -> String {
    let data = format!(
        "{}|{}|{}|{}|{}|{}|{}|{}",
        message.version,
        message.kind,
        message.cluster_id,
        message.node_id,
        message.project_id,
        message.timestamp,
        message.nonce,
        message.revision.as_deref().unwrap_or(""),
    );
    let key = blake3::derive_key("ax-standalone-udp-notification-v1", token.as_bytes());
    blake3::keyed_hash(&key, data.as_bytes())
        .to_hex()
        .to_string()
}

fn packet(
    kind: &str,
    config: &ServerConfig,
    project_id: &str,
    revision: Option<String>,
    token: &str,
) -> Datagram {
    let mut message = Datagram {
        version: 1,
        kind: kind.to_owned(),
        cluster_id: config.cluster_id.clone(),
        node_id: config.node_id.clone(),
        project_id: project_id.to_owned(),
        timestamp: now_seconds(),
        nonce: uuid::Uuid::new_v4().simple().to_string(),
        revision,
        signature: String::new(),
    };
    message.signature = sign(&message, token);
    message
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn decode(raw: &[u8], config: &ServerConfig, kind: &str, token: &str) -> Option<Datagram> {
    unverified(raw, config, kind).filter(|message| signed_by(message, token))
}

/// True when `token` produced the message's signature.
fn signed_by(message: &Datagram, token: &str) -> bool {
    bool::from(
        sign(message, token)
            .as_bytes()
            .ct_eq(message.signature.as_bytes()),
    )
}

/// Every check of [`decode`] except the signature itself: size, shape, cluster,
/// ids, freshness and kind. Cheap, so it runs before any key lookup.
fn unverified(raw: &[u8], config: &ServerConfig, kind: &str) -> Option<Datagram> {
    if raw.len() > MAX_MESSAGE_BYTES {
        return None;
    }
    let message: Datagram = serde_json::from_slice(raw).ok()?;
    if message.version != 1
        || message.kind != kind
        || message.cluster_id != config.cluster_id
        || message.node_id == config.node_id
        || !valid_id(&message.node_id)
        || !valid_id(&message.project_id)
        || message.nonce.len() != 32
        || !message.nonce.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    if message.timestamp.abs_diff(now_seconds()) > CLOCK_SKEW_SECS {
        return None;
    }
    if message.signature.len() != 64 || !message.signature.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match kind {
        "register" if message.revision.is_none() => Some(message),
        "changed"
            if message
                .revision
                .as_ref()
                .is_some_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())) =>
        {
            Some(message)
        }
        _ => None,
    }
}

fn local_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

const MAX_REMEMBERED_NONCES: usize = 4096;

/// Nonces of accepted datagrams, kept until the message would fail the clock
/// check anyway. A captured datagram sent again is rejected.
#[derive(Default)]
struct ReplayGuard {
    seen: HashMap<String, u64>,
}

impl ReplayGuard {
    /// True the first time a datagram's nonce is seen while it is still fresh.
    /// Call only after the signature was verified.
    fn first_use(&mut self, message: &Datagram, now: u64) -> bool {
        self.seen.retain(|_, expires| *expires >= now);
        let key = format!(
            "{}|{}|{}",
            message.project_id, message.node_id, message.nonce
        );
        if self.seen.contains_key(&key) {
            return false;
        }
        if self.seen.len() >= MAX_REMEMBERED_NONCES {
            if let Some(oldest) = self
                .seen
                .iter()
                .min_by_key(|(_, expires)| **expires)
                .map(|(key, _)| key.clone())
            {
                self.seen.remove(&oldest);
            }
        }
        self.seen
            .insert(key, message.timestamp.saturating_add(CLOCK_SKEW_SECS));
        true
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.seen.len()
    }
}

#[derive(Clone)]
struct Registration {
    address: SocketAddr,
    last_seen: u64,
    /// The node's push key: change hints to it are signed with it.
    key: String,
}

type Registry = Arc<Mutex<HashMap<(String, String), Registration>>>;

/// Size and modification time of every file a primary snapshot is built from:
/// the project database and its WAL, the MCP logs directly inside the
/// project's `.ax` folder, and the shared usage database with its WAL. Shared
/// memory files, locks and daemon state are left out: they change without a
/// data change.
type Fingerprint = Vec<(PathBuf, Option<(u64, SystemTime)>)>;

fn change_fingerprint(project_root: &Path, usage_db: &Path) -> Fingerprint {
    let stat = |path: &Path| {
        std::fs::symlink_metadata(path)
            .ok()
            .filter(|meta| meta.is_file())
            .map(|meta| (meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)))
    };
    let mut files: Fingerprint = std::fs::read_dir(project_root.join(".ax"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name == "ax.db"
                        || name == "ax.db-wal"
                        // The project's own history store (chats, sessions, notes).
                        || name == ax_usage::HISTORY_DB_FILENAME
                        || name == "history.db-wal"
                        || (name.starts_with("mcp-verbose") && name.ends_with(".log"))
                })
        })
        .filter_map(|path| stat(&path).map(|meta| (path, Some(meta))))
        .collect();
    files.sort();
    let mut wal = usage_db.as_os_str().to_owned();
    wal.push("-wal");
    for path in [usage_db.to_path_buf(), PathBuf::from(wal)] {
        let meta = stat(&path);
        files.push((path, meta));
    }
    files
}

/// Decides when the primary builds a snapshot to compare revisions. Building
/// one exports the native data and merges all retained history, so it runs
/// only for projects with a live replica registration and only after one of
/// the snapshot's source files changed.
#[derive(Default)]
struct ChangeDetector {
    seen: HashMap<String, (Fingerprint, String)>,
}

impl ChangeDetector {
    /// Returns the new revision when registered replicas should get a hint.
    async fn poll<F, Fut>(
        &mut self,
        project_id: &str,
        has_peers: bool,
        fingerprint: impl Fn() -> Fingerprint,
        export: F,
    ) -> Option<String>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<String, String>>,
    {
        if !has_peers {
            return None;
        }
        if self
            .seen
            .get(project_id)
            .is_some_and(|(known, _)| *known == fingerprint())
        {
            return None;
        }
        let revision = match export().await {
            Ok(revision) => revision,
            Err(error) => {
                tracing::warn!(project = %project_id, "UDP change detection could not read snapshot: {}", error);
                return None;
            }
        };
        // Take the fingerprint after the export so the export's own writes do
        // not count as a change. A write that lands during the export is
        // picked up by the replicas' periodic sync.
        let previous = self
            .seen
            .insert(project_id.to_owned(), (fingerprint(), revision.clone()));
        match previous {
            Some((_, old)) if old != revision => Some(revision),
            _ => None,
        }
    }
}

/// The UDP address the primary listens on: the same IP as its HTTP listener,
/// so a loopback-only node never opens UDP on other interfaces.
pub(crate) fn push_listen_addr(http_bind: SocketAddr, udp_port: u16) -> SocketAddr {
    SocketAddr::new(http_bind.ip(), udp_port)
}

async fn bind_primary_socket(http_bind: SocketAddr, udp_port: u16) -> Result<UdpSocket, String> {
    UdpSocket::bind(push_listen_addr(http_bind, udp_port))
        .await
        .map_err(|e| format!("cannot bind UDP push listener: {e}"))
}

/// The push keys of every paired node, per (node, project), read from the
/// access database in one query and reused for [`PUSH_KEY_TTL_SECS`].
///
/// A heartbeat for a node id outside the snapshot is dropped without a
/// query, so the database load stays at one read per lifetime whatever node
/// ids a LAN sender makes up, and a flood of made-up ids cannot evict a real
/// node's keys. A newly paired node registers once the snapshot refreshes.
#[derive(Default)]
struct PushKeyCache {
    entries: HashMap<(String, String), Vec<String>>,
    /// When the snapshot must be read again; 0 before the first read.
    expires: u64,
    /// Access-database lookups made so far.
    lookups: usize,
}

impl PushKeyCache {
    async fn keys(
        &mut self,
        access_db: &sqlx::SqlitePool,
        node_id: &str,
        project_id: &str,
        now: u64,
    ) -> Option<Vec<String>> {
        if self.lookups == 0 || self.expires < now {
            self.lookups += 1;
            // Expire and forget first: a failed read accepts nothing until it
            // is retried after a lifetime, instead of on every datagram.
            self.expires = now.saturating_add(PUSH_KEY_TTL_SECS);
            self.entries.clear();
            let rows = ax_global_db::access::all_node_push_keys(access_db)
                .await
                .ok()?;
            for (node, project, key) in rows {
                if self.entries.len() >= MAX_CACHED_PUSH_KEYS
                    && !self.entries.contains_key(&(node.clone(), project.clone()))
                {
                    tracing::warn!(
                        "more than {MAX_CACHED_PUSH_KEYS} paired node projects; UDP registration ignores the rest"
                    );
                    break;
                }
                self.entries.entry((node, project)).or_default().push(key);
            }
        }
        self.entries
            .get(&(node_id.to_owned(), project_id.to_owned()))
            .cloned()
    }
}

/// A heartbeat from a paired replica, with that replica's push key.
///
/// Only a node that holds a live credential with access to the project can
/// sign one: the key comes from its own credential, never from the shared
/// project key, so a holder of that key cannot redirect another node's hints.
async fn accept_registration(
    keys: &mut PushKeyCache,
    access_db: &sqlx::SqlitePool,
    config: &ServerConfig,
    raw: &[u8],
    now: u64,
) -> Option<(Datagram, String)> {
    // Shape, cluster and freshness first: a datagram that fails them never
    // reaches the access database.
    let message = unverified(raw, config, "register")?;
    if !config.projects.iter().any(|p| p.id == message.project_id) {
        return None;
    }
    let keys = keys
        .keys(access_db, &message.node_id, &message.project_id, now)
        .await?;
    let key = keys.into_iter().find(|key| signed_by(&message, key))?;
    Some((message, key))
}

/// Primary: register only authenticated replicas. Never trust a discovered
/// primary or a claimed IP in packet JSON: use the UDP socket source address.
/// `http_bind` is the HTTP listener's address; UDP binds the same IP.
pub async fn primary(
    config: ServerConfig,
    http_bind: SocketAddr,
    udp_port: u16,
) -> Result<(), String> {
    if config.role != NodeRole::Primary {
        return Err("UDP primary registration requires a primary node".into());
    }
    let socket = Arc::new(bind_primary_socket(http_bind, udp_port).await?);
    let registry: Registry = Arc::new(Mutex::new(HashMap::new()));
    let access_db_path = ax_global_db::global_db_path().map_err(|e| e.to_string())?;
    let access_db = ax_global_db::open_and_init(&access_db_path)
        .await
        .map_err(|e| e.to_string())?;
    let receive_socket = socket.clone();
    let receive_registry = registry.clone();
    let receive_config = config.clone();
    let receive_access_db = access_db.clone();
    let _receiver = tokio::spawn(async move {
        let mut buf = [0u8; MAX_MESSAGE_BYTES + 1];
        let mut replays = ReplayGuard::default();
        let mut push_keys = PushKeyCache::default();
        loop {
            let Ok((length, sender)) = receive_socket.recv_from(&mut buf).await else {
                continue;
            };
            if !local_lan(sender.ip()) || length > MAX_MESSAGE_BYTES {
                continue;
            }
            let Some((message, push_key)) = accept_registration(
                &mut push_keys,
                &receive_access_db,
                &receive_config,
                &buf[..length],
                now_seconds(),
            )
            .await
            else {
                continue;
            };
            if !replays.first_use(&message, now_seconds()) {
                continue;
            }
            if let Err(error) = crate::server_http::record_replica_endpoint(
                &receive_access_db,
                &message.node_id,
                &sender.to_string(),
            )
            .await
            {
                tracing::warn!(
                    node = %message.node_id,
                    project = %message.project_id,
                    "authenticated replica registration rejected: {}",
                    error
                );
                continue;
            }
            let mut peers = receive_registry.lock().await;
            peers.retain(|_, peer| {
                now_seconds().saturating_sub(peer.last_seen) <= REGISTRATION_LIFETIME_SECS
            });
            let key = (message.project_id, message.node_id);
            if peers.len() < MAX_REGISTERED_NODES || peers.contains_key(&key) {
                peers.insert(
                    key,
                    Registration {
                        address: sender,
                        last_seen: now_seconds(),
                        key: push_key,
                    },
                );
            }
        }
    });
    let mut detector = ChangeDetector::default();
    let usage_db = ax_usage::usage_db_path();
    loop {
        for project in &config.projects {
            let peers: Vec<(SocketAddr, String)> = {
                let mut registry = registry.lock().await;
                registry.retain(|_, peer| {
                    now_seconds().saturating_sub(peer.last_seen) <= REGISTRATION_LIFETIME_SECS
                });
                registry
                    .iter()
                    .filter(|((id, _), _)| id == &project.id)
                    .map(|(_, registration)| (registration.address, registration.key.clone()))
                    .collect()
            };
            let Some(revision) = detector
                .poll(
                    &project.id,
                    !peers.is_empty(),
                    || change_fingerprint(&project.path, &usage_db),
                    || async {
                        server_snapshot::export(&config, &project.id)
                            .await
                            .map(|snapshot| snapshot.revision)
                    },
                )
                .await
            else {
                continue;
            };
            for (peer, key) in peers {
                let message = packet(
                    "changed",
                    &config,
                    &project.id,
                    Some(revision.clone()),
                    &key,
                );
                let Ok(payload) = serde_json::to_vec(&message) else {
                    continue;
                };
                if let Err(error) = socket.send_to(&payload, peer).await {
                    tracing::warn!("UDP change notification send failed: {}", error);
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(CHANGE_CHECK_SECS)).await;
    }
}

/// Replica: send signed UDP registrations from its receive socket and pull
/// through the configured, authenticated primary HTTPS endpoint on change.
/// Periodic HTTPS sync in server_http remains the fallback for lost packets.
pub async fn replica(
    config: ServerConfig,
    config_path: PathBuf,
    udp_port: u16,
    auto_apply_memories: bool,
) -> Result<(), String> {
    if config.role != NodeRole::Replica {
        return Err("UDP replica notification requires a replica node".into());
    }
    let credential_config = config.clone();
    replica_with(
        config,
        config_path,
        udp_port,
        auto_apply_memories,
        Duration::from_secs(HEARTBEAT_SECS),
        move || {
            server_replica::node_credential(&credential_config)
                .map(|credential| ax_global_db::access::node_push_key(&credential))
        },
    )
    .await
}

/// Stops the heartbeat task when the replica's receive loop ends.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// [`replica`] with the heartbeat interval and the push-key source given.
/// `push_key` returns this node's current push key, or why it has none.
async fn replica_with(
    config: ServerConfig,
    config_path: PathBuf,
    udp_port: u16,
    auto_apply_memories: bool,
    heartbeat: Duration,
    push_key: impl Fn() -> Result<String, String> + Send + 'static,
) -> Result<(), String> {
    let base = config
        .primary_url
        .as_deref()
        .ok_or("replica requires an explicitly configured primary")?;
    let url = reqwest::Url::parse(base).map_err(|e| e.to_string())?;
    let host = url.host_str().ok_or("primary origin has no hostname")?;
    let primary_addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, udp_port))
        .await
        .map_err(|e| format!("cannot resolve primary for UDP registration: {e}"))?
        .filter(|address| local_lan(address.ip()))
        .collect();
    if primary_addresses.is_empty() {
        return Err(
            "UDP notifications are LAN-only; use periodic HTTPS sync for remote primary".into(),
        );
    }
    let socket = Arc::new(
        UdpSocket::bind(("0.0.0.0", 0))
            .await
            .map_err(|e| format!("cannot bind UDP notification socket: {e}"))?,
    );
    // Heartbeats and change hints are signed with this node's own key. It is
    // read again before every heartbeat: a node that pairs while running
    // starts push, and one that pairs again signs with its new credential.
    // Until it has one it sends nothing, and polling reports the reason.
    let key: Arc<std::sync::RwLock<Option<String>>> = Arc::default();
    let heartbeat_socket = socket.clone();
    let heartbeat_config = config.clone();
    let heartbeat_key = key.clone();
    let _registration_task = AbortOnDrop(tokio::spawn(async move {
        let mut reported: Option<String> = None;
        loop {
            let current = match push_key() {
                Ok(current) => {
                    if reported.take().is_some() {
                        tracing::info!("UDP push resumed with this node's credential");
                    }
                    Some(current)
                }
                Err(error) => {
                    if reported.as_ref() != Some(&error) {
                        tracing::warn!(
                            "UDP push paused until this node pairs; HTTPS polling remains active: {}",
                            error
                        );
                        reported = Some(error);
                    }
                    None
                }
            };
            if let Ok(mut shared) = heartbeat_key.write() {
                shared.clone_from(&current);
            }
            if let Some(current) = current.as_deref() {
                for project in &heartbeat_config.projects {
                    let message = packet("register", &heartbeat_config, &project.id, None, current);
                    if let Ok(payload) = serde_json::to_vec(&message) {
                        for address in &primary_addresses {
                            let _ = heartbeat_socket.send_to(&payload, address).await;
                        }
                    }
                }
            }
            tokio::time::sleep(heartbeat).await;
        }
    }));
    let mut previous_change: HashMap<String, String> = HashMap::new();
    let mut replays = ReplayGuard::default();
    let mut buf = [0u8; MAX_MESSAGE_BYTES + 1];
    loop {
        let (length, source) = socket
            .recv_from(&mut buf)
            .await
            .map_err(|e| format!("UDP notification receive failed: {e}"))?;
        if length > MAX_MESSAGE_BYTES || !local_lan(source.ip()) {
            continue;
        }
        let Ok(untrusted) = serde_json::from_slice::<Datagram>(&buf[..length]) else {
            continue;
        };
        if !config.projects.iter().any(|p| p.id == untrusted.project_id) {
            continue;
        }
        // The key the last heartbeat was signed with: the primary signs its
        // hints with the key it registered from that heartbeat.
        let Some(current) = key.read().ok().and_then(|key| key.clone()) else {
            continue;
        };
        let Some(message) = decode(&buf[..length], &config, "changed", &current) else {
            continue;
        };
        if !replays.first_use(&message, now_seconds()) {
            continue;
        }
        let Some(revision) = message.revision else {
            continue;
        };
        if previous_change.get(&message.project_id) == Some(&revision) {
            continue;
        }
        previous_change.insert(message.project_id, revision);
        if let Err(error) = server_replica::sync_with_apply(&config_path, auto_apply_memories).await
        {
            tracing::warn!("UDP-triggered replica sync failed: {}", error);
            // Periodic polling will retry; an identical later notification
            // should also be able to retry, so forget the failed revision.
            previous_change.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(role: NodeRole) -> ServerConfig {
        ServerConfig {
            schema_version: 1,
            cluster_id: "test-cluster".into(),
            node_id: "primary".into(),
            role,
            primary_url: None,
            projects: vec![],
        }
    }

    #[test]
    fn registration_is_authenticated_per_project() {
        let config = config(NodeRole::Replica);
        let message = packet(
            "register",
            &config,
            "work",
            None,
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        );
        let bytes = serde_json::to_vec(&message).unwrap();
        let primary = ServerConfig {
            node_id: "other".into(),
            role: NodeRole::Primary,
            ..config
        };
        assert!(decode(
            &bytes,
            &primary,
            "register",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        )
        .is_some());
        assert!(decode(
            &bytes,
            &primary,
            "register",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        )
        .is_none());
        assert!(decode(
            &bytes,
            &primary,
            "changed",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        )
        .is_none());
    }

    #[tokio::test]
    async fn only_a_paired_node_signs_a_heartbeat() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let db = ax_global_db::open_and_init(&dir.path().join("access.db"))
            .await
            .unwrap();
        ax_global_db::access::register_trusted_replica(&db, "replica", "replica", None, "work")
            .await
            .unwrap();
        let credential = ax_global_db::access::issue_node_credential(&db, "replica", None)
            .await
            .unwrap()
            .token;
        let mut primary = config(NodeRole::Primary);
        primary.projects = vec![crate::server_config::ProjectRegistration {
            id: "work".into(),
            path: dir.path().into(),
            token_env: "AX_TEST_UNUSED_PUSH_KEY".into(),
        }];
        let mut replica = config(NodeRole::Replica);
        replica.node_id = "replica".into();
        let heartbeat = |key: &str| {
            serde_json::to_vec(&packet("register", &replica, "work", None, key)).unwrap()
        };
        let key = ax_global_db::access::node_push_key(&credential);
        let now = now_seconds();
        let mut cache = PushKeyCache::default();
        let (message, accepted) =
            accept_registration(&mut cache, &db, &primary, &heartbeat(&key), now)
                .await
                .unwrap();
        assert_eq!(message.node_id, "replica");
        assert_eq!(accepted, key);
        // The shared project key (or any other secret) does not sign a heartbeat.
        let shared = "s".repeat(48);
        assert!(
            accept_registration(&mut cache, &db, &primary, &heartbeat(&shared), now)
                .await
                .is_none()
        );
        // A revoked node's key is gone with its credential, at the latest
        // once the cached lookup expires.
        ax_global_db::access::revoke_node(&db, "replica")
            .await
            .unwrap();
        let expired = now + PUSH_KEY_TTL_SECS + 1;
        assert!(
            accept_registration(&mut cache, &db, &primary, &heartbeat(&key), expired)
                .await
                .is_none()
        );
        assert!(accept_registration(
            &mut PushKeyCache::default(),
            &db,
            &primary,
            &heartbeat(&key),
            now
        )
        .await
        .is_none());
    }

    /// The primary's receive loop runs serially, so a datagram that cannot be
    /// valid must not cost an access-database query, and repeated forgeries
    /// for a real node cost at most one per cache lifetime.
    #[tokio::test]
    async fn junk_heartbeats_do_not_query_the_access_database_per_packet() {
        let dir = tempfile::tempdir().unwrap();
        let db = ax_global_db::open_and_init(&dir.path().join("access.db"))
            .await
            .unwrap();
        ax_global_db::access::register_trusted_replica(&db, "replica", "replica", None, "work")
            .await
            .unwrap();
        let mut primary = config(NodeRole::Primary);
        primary.projects = vec![crate::server_config::ProjectRegistration {
            id: "work".into(),
            path: dir.path().into(),
            token_env: "AX_TEST_UNUSED_PUSH_KEY".into(),
        }];
        let mut replica = config(NodeRole::Replica);
        replica.node_id = "replica".into();
        let forged = || {
            serde_json::to_vec(&packet("register", &replica, "work", None, "forged-secret"))
                .unwrap()
        };
        let now = now_seconds();
        let mut cache = PushKeyCache::default();
        // Wrong cluster, stale timestamp, malformed signature: rejected unread.
        let mut other_cluster = replica.clone();
        other_cluster.cluster_id = "other".into();
        let mut stale = packet("register", &replica, "work", None, "forged-secret");
        stale.timestamp = now - CLOCK_SKEW_SECS - 10;
        stale.signature = sign(&stale, "forged-secret");
        let mut unsigned = packet("register", &replica, "work", None, "forged-secret");
        unsigned.signature = String::new();
        for raw in [
            serde_json::to_vec(&packet("register", &other_cluster, "work", None, "x")).unwrap(),
            serde_json::to_vec(&stale).unwrap(),
            serde_json::to_vec(&unsigned).unwrap(),
        ] {
            assert!(accept_registration(&mut cache, &db, &primary, &raw, now)
                .await
                .is_none());
        }
        assert_eq!(cache.lookups, 0);
        // Well-formed forgeries for a real node: one lookup, then the cache.
        for _ in 0..5 {
            assert!(
                accept_registration(&mut cache, &db, &primary, &forged(), now)
                    .await
                    .is_none()
            );
        }
        assert_eq!(cache.lookups, 1);
        // After the cache lifetime the keys are read again.
        assert!(accept_registration(
            &mut cache,
            &db,
            &primary,
            &forged(),
            now + PUSH_KEY_TTL_SECS + 1
        )
        .await
        .is_none());
        assert_eq!(cache.lookups, 2);
    }

    /// Well-formed heartbeats that each claim a different, unknown node id
    /// must not cost one access-database query apiece: the lookups stay
    /// bounded per cache lifetime whatever ids a LAN sender makes up, and a
    /// paired node's heartbeat is still accepted afterwards.
    #[tokio::test]
    async fn heartbeats_for_many_unknown_node_ids_do_not_query_per_packet() {
        let dir = tempfile::tempdir().unwrap();
        let db = ax_global_db::open_and_init(&dir.path().join("access.db"))
            .await
            .unwrap();
        ax_global_db::access::register_trusted_replica(&db, "replica", "replica", None, "work")
            .await
            .unwrap();
        let credential = ax_global_db::access::issue_node_credential(&db, "replica", None)
            .await
            .unwrap()
            .token;
        let mut primary = config(NodeRole::Primary);
        primary.projects = vec![crate::server_config::ProjectRegistration {
            id: "work".into(),
            path: dir.path().into(),
            token_env: "AX_TEST_UNUSED_PUSH_KEY".into(),
        }];
        let now = now_seconds();
        let mut cache = PushKeyCache::default();
        let mut forger = config(NodeRole::Replica);
        for i in 0..(MAX_CACHED_PUSH_KEYS + 100) {
            forger.node_id = format!("made-up-{i}");
            let raw =
                serde_json::to_vec(&packet("register", &forger, "work", None, "forged")).unwrap();
            assert!(accept_registration(&mut cache, &db, &primary, &raw, now)
                .await
                .is_none());
        }
        assert!(cache.lookups <= 1, "{} lookups", cache.lookups);
        let mut replica = config(NodeRole::Replica);
        replica.node_id = "replica".into();
        let key = ax_global_db::access::node_push_key(&credential);
        let raw = serde_json::to_vec(&packet("register", &replica, "work", None, &key)).unwrap();
        assert!(accept_registration(&mut cache, &db, &primary, &raw, now)
            .await
            .is_some());
        assert!(cache.lookups <= 1, "{} lookups", cache.lookups);
    }

    /// A replica that pairs, or pairs again, while `ax server run` runs signs
    /// its next heartbeats with the credential it holds then.
    #[tokio::test]
    async fn a_replica_signs_heartbeats_with_the_credential_it_holds_now() {
        let dir = tempfile::tempdir().unwrap();
        let primary_socket = UdpSocket::bind(("127.0.0.1", 0)).await.unwrap();
        let port = primary_socket.local_addr().unwrap().port();
        let mut replica = config(NodeRole::Replica);
        replica.node_id = "replica".into();
        replica.primary_url = Some("https://127.0.0.1:9".into());
        replica.projects = vec![crate::server_config::ProjectRegistration {
            id: "work".into(),
            path: dir.path().into(),
            token_env: "AX_TEST_UNUSED_PUSH_KEY".into(),
        }];
        let primary = ServerConfig {
            node_id: "primary".into(),
            role: NodeRole::Primary,
            ..replica.clone()
        };
        let current: Arc<std::sync::Mutex<Option<String>>> = Arc::default();
        let source = current.clone();
        let task = tokio::spawn(replica_with(
            replica,
            dir.path().join("replica.json"),
            port,
            false,
            Duration::from_millis(20),
            move || {
                source
                    .lock()
                    .unwrap()
                    .clone()
                    .ok_or_else(|| "not paired".to_string())
            },
        ));
        let mut buf = [0u8; MAX_MESSAGE_BYTES + 1];
        // Not paired yet: nothing is sent, and push waits instead of giving up.
        assert!(tokio::time::timeout(
            Duration::from_millis(200),
            primary_socket.recv_from(&mut buf)
        )
        .await
        .is_err());
        assert!(!task.is_finished(), "push gave up before the node paired");
        // A heartbeat signed with `key` arrives within a few intervals.
        async fn signed_by(
            socket: &UdpSocket,
            primary: &ServerConfig,
            key: &str,
            buf: &mut [u8],
        ) -> bool {
            tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    let (length, _) = socket.recv_from(buf).await.unwrap();
                    if decode(&buf[..length], primary, "register", key).is_some() {
                        return;
                    }
                }
            })
            .await
            .is_ok()
        }
        *current.lock().unwrap() = Some("first-push-key".into());
        assert!(signed_by(&primary_socket, &primary, "first-push-key", &mut buf).await);
        // Paired again: the new credential's key signs from now on.
        *current.lock().unwrap() = Some("second-push-key".into());
        assert!(signed_by(&primary_socket, &primary, "second-push-key", &mut buf).await);
        task.abort();
    }

    #[test]
    fn rejects_forged_or_cross_cluster_notifications() {
        let sender = config(NodeRole::Primary);
        let msg = packet(
            "changed",
            &sender,
            "project",
            Some("a".repeat(64)),
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        );
        let mut receiver = config(NodeRole::Replica);
        receiver.node_id = "replica".into();
        assert!(decode(
            &serde_json::to_vec(&msg).unwrap(),
            &receiver,
            "changed",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        )
        .is_some());
        receiver.cluster_id = "another".into();
        assert!(decode(
            &serde_json::to_vec(&msg).unwrap(),
            &receiver,
            "changed",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        )
        .is_none());
    }

    #[tokio::test]
    async fn primary_listens_on_the_http_bind_address_only() {
        let loopback: SocketAddr = "127.0.0.1:8443".parse().unwrap();
        assert_eq!(
            push_listen_addr(loopback, 9443),
            "127.0.0.1:9443".parse::<SocketAddr>().unwrap()
        );
        let loopback_v6: SocketAddr = "[::1]:8443".parse().unwrap();
        assert_eq!(
            push_listen_addr(loopback_v6, 9443),
            "[::1]:9443".parse::<SocketAddr>().unwrap()
        );
        let lan: SocketAddr = "192.168.1.20:8443".parse().unwrap();
        assert_eq!(push_listen_addr(lan, 9443).ip(), lan.ip());
        // The socket the primary opens is bound to the HTTP IP, not a wildcard.
        let socket = bind_primary_socket(loopback, 0).await.unwrap();
        let local = socket.local_addr().unwrap();
        assert!(local.ip().is_loopback(), "bound to {local}");
        assert_eq!(local.ip(), loopback.ip());
    }

    #[test]
    fn a_replayed_datagram_is_rejected() {
        let sender = config(NodeRole::Replica);
        let message = packet("register", &sender, "work", None, &"a".repeat(32));
        let mut seen = ReplayGuard::default();
        let now = message.timestamp;
        assert!(seen.first_use(&message, now));
        assert!(!seen.first_use(&message, now + 1));
        let fresh = packet("register", &sender, "work", None, &"a".repeat(32));
        assert!(seen.first_use(&fresh, now + 1));
        // A nonce is forgotten only after the message could no longer pass the clock check.
        assert!(!seen.first_use(&message, now + CLOCK_SKEW_SECS));
    }

    #[test]
    fn the_replay_guard_stays_bounded() {
        let sender = config(NodeRole::Replica);
        let mut seen = ReplayGuard::default();
        let now = now_seconds();
        for _ in 0..MAX_REMEMBERED_NONCES + 10 {
            let message = packet("register", &sender, "work", None, &"a".repeat(32));
            assert!(seen.first_use(&message, now));
        }
        assert!(seen.len() <= MAX_REMEMBERED_NONCES);
    }

    #[tokio::test]
    async fn primary_builds_a_snapshot_only_for_live_replicas_after_a_source_change() {
        use std::{cell::Cell, rc::Rc};
        let mut detector = ChangeDetector::default();
        let fingerprint = Rc::new(Cell::new(1u64));
        let exports = Rc::new(Cell::new(0u32));
        let revision = Rc::new(Cell::new("a"));
        let fp = || {
            let fingerprint = fingerprint.clone();
            move || {
                vec![(
                    PathBuf::from("ax.db"),
                    Some((fingerprint.get(), UNIX_EPOCH)),
                )]
            }
        };
        let export = || {
            let exports = exports.clone();
            let revision = revision.clone();
            move || {
                exports.set(exports.get() + 1);
                let value = revision.get().to_owned();
                async move { Ok::<_, String>(value) }
            }
        };
        // No registered replica: nothing is exported.
        for _ in 0..3 {
            assert_eq!(detector.poll("p", false, fp(), export()).await, None);
        }
        assert_eq!(exports.get(), 0);
        // First look records the baseline without a hint.
        assert_eq!(detector.poll("p", true, fp(), export()).await, None);
        assert_eq!(exports.get(), 1);
        // Unchanged source files: no export, however often the loop runs.
        for _ in 0..5 {
            assert_eq!(detector.poll("p", true, fp(), export()).await, None);
        }
        assert_eq!(exports.get(), 1);
        // A changed file with a new revision sends one hint.
        fingerprint.set(2);
        revision.set("b");
        assert_eq!(
            detector.poll("p", true, fp(), export()).await,
            Some("b".into())
        );
        assert_eq!(exports.get(), 2);
        // A changed file with the same revision exports but sends nothing.
        fingerprint.set(3);
        assert_eq!(detector.poll("p", true, fp(), export()).await, None);
        assert_eq!(exports.get(), 3);
    }

    #[test]
    fn fingerprint_follows_project_files_and_the_usage_database() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax/server")).unwrap();
        let usage = dir.path().join("usage.db");
        std::fs::write(dir.path().join(".ax/ax.db"), "one").unwrap();
        let first = change_fingerprint(dir.path(), &usage);
        assert_eq!(first, change_fingerprint(dir.path(), &usage));
        // Staging under subfolders, shared memory and daemon state are not source changes.
        std::fs::write(dir.path().join(".ax/server/staged.json"), "x").unwrap();
        std::fs::write(dir.path().join(".ax/ax.db-shm"), "x").unwrap();
        std::fs::write(dir.path().join(".ax/daemon.json"), "x").unwrap();
        assert_eq!(first, change_fingerprint(dir.path(), &usage));
        std::fs::write(dir.path().join(".ax/ax.db-wal"), "frame").unwrap();
        assert_ne!(first, change_fingerprint(dir.path(), &usage));
        std::fs::write(dir.path().join(".ax/mcp-verbose-2026-10-12.log"), "line").unwrap();
        let second = change_fingerprint(dir.path(), &usage);
        assert_ne!(first, second);
        std::fs::write(&usage, "rows").unwrap();
        assert_ne!(second, change_fingerprint(dir.path(), &usage));
    }

    #[test]
    fn refuses_wan_address_for_unauthenticated_lan_routing() {
        assert!(!local_lan("8.8.8.8".parse().unwrap()));
        assert!(local_lan("192.168.1.10".parse().unwrap()));
    }
}

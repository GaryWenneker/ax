//! The on-disk spool under `<project>/.ax/offline/` (SPEC.md sections 2, 4, 5).
//!
//! Every state change is a single rename or a no-clobber hard link, so a crash
//! leaves each event in exactly one lifecycle folder, and two workers can
//! never both own one event. Nothing here deletes an event that has no
//! receipt permitting cleanup.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::is_valid_event_id;
use crate::limits::Limits;
use crate::model::{now_rfc3339, Event, Manifest, Publication, ReadyMarker, Receipt};
use crate::validate::RejectionCode;

/// Audit trail of manual resolutions, one JSON object per line.
pub const AUDIT_FILE: &str = "resolutions.jsonl";

const PROTOCOL_MD: &str = include_str!("../templates/protocol.md");

/// Version of the protocol guide (`templates/protocol.md`) this ax ships.
/// Raise it with every change to the template: [`Spool::init`] then
/// refreshes every unmodified older copy (P04-R05-F05).
pub const PROTOCOL_VERSION: u32 = 5;

/// First line of a protocol guide ax wrote:
/// `<!-- ax-offline-protocol v<version> blake3:<hash of the rest> -->`.
/// The hash tells an unmodified copy from one a person edited.
const PROTOCOL_STAMP_PREFIX: &str = "<!-- ax-offline-protocol v";

/// Guides earlier ax versions wrote without a stamp (versions 1 to 4), as
/// `(length, FNV-1a 64 hash)` of their text with LF line ends. A file equal
/// to one of them is unmodified and refreshed; any other unstamped file is
/// a person's and is kept.
const LEGACY_PROTOCOLS: [(usize, u64); 4] = [
    (4437, 0x07b6_4cc1_af78_c263),
    (4502, 0xf05a_42cf_00f2_71a7),
    (5496, 0x64cd_4ed7_1702_5ea5),
    (6281, 0x06ba_fca8_cd60_55b2),
];

const EVENT_SCHEMA: &str = include_str!("../templates/event-v1.schema.json");
const RECEIPT_SCHEMA: &str = include_str!("../templates/receipt-v1.schema.json");
const SNAPSHOT_SCHEMA: &str = include_str!("../templates/snapshot-v1.schema.json");

/// The lifecycle and support folders of the spool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpoolDir {
    Pending,
    Staging,
    Processing,
    Synced,
    Rejected,
    Conflicts,
    Receipts,
    Context,
    Implementation,
    Schemas,
}

impl SpoolDir {
    pub const ALL: [SpoolDir; 10] = [
        Self::Pending,
        Self::Staging,
        Self::Processing,
        Self::Synced,
        Self::Rejected,
        Self::Conflicts,
        Self::Receipts,
        Self::Context,
        Self::Implementation,
        Self::Schemas,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Staging => "staging",
            Self::Processing => "processing",
            Self::Synced => "synced",
            Self::Rejected => "rejected",
            Self::Conflicts => "conflicts",
            Self::Receipts => "receipts",
            Self::Context => "context",
            Self::Implementation => "implementation",
            Self::Schemas => "schemas",
        }
    }
}

#[derive(Debug)]
pub enum SpoolError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    /// A spool folder or event is a symbolic link or not a regular file.
    UnsafePath(PathBuf),
    /// An event with this id already exists with different content.
    Collision {
        event_id: String,
    },
    /// Publishing would exceed `max_storage_bytes`; nothing was deleted.
    StoragePressure {
        used: u64,
        needed: u64,
        limit: u64,
    },
    /// The manifest names another project.
    ProjectMismatch,
    InvalidEventId,
    TooLarge {
        size: u64,
        limit: u64,
    },
    /// Offline persistence is switched off for this project.
    Disabled,
    /// The `transports` configuration forbids the offline transport for
    /// this project (OD-15): a refusal by policy, nothing was written.
    TransportForbidden,
    Json(serde_json::Error),
}

impl std::fmt::Display for SpoolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::UnsafePath(p) => {
                write!(f, "{}: symbolic link or not a regular file", p.display())
            }
            Self::Collision { event_id } => {
                write!(f, "event {event_id} already exists with different content")
            }
            Self::StoragePressure {
                used,
                needed,
                limit,
            } => write!(
                f,
                "offline spool is full: {used} bytes used, {needed} more needed, limit {limit}"
            ),
            Self::ProjectMismatch => write!(f, "the offline manifest belongs to another project"),
            Self::InvalidEventId => write!(f, "invalid event id"),
            Self::TooLarge { size, limit } => write!(f, "event is {size} bytes, limit {limit}"),
            Self::Disabled => write!(f, "offline persistence is disabled for this project"),
            Self::TransportForbidden => f.write_str(crate::config::OFFLINE_FORBIDDEN),
            Self::Json(e) => write!(f, "json: {e}"),
        }
    }
}

impl std::error::Error for SpoolError {}

/// Start of the message of a [`SpoolError`] that refused an event because
/// it contains a credential.
pub const CREDENTIAL_REFUSAL: &str = "credential_detected";

impl SpoolError {
    /// The refusal of an event that contains a credential at `field` (a
    /// path such as `$.payload.body`, never the value). Carried as
    /// [`SpoolError::Json`] so existing matches on `SpoolError` keep
    /// compiling and the transport chain treats it as an invalid event.
    fn credential(field: &str) -> Self {
        Self::Json(<serde_json::Error as serde::de::Error>::custom(format!(
            "{CREDENTIAL_REFUSAL}: {field}; events must not contain credentials"
        )))
    }

    /// True when publishing refused the event because it contains a
    /// credential.
    pub fn is_credential_refusal(&self) -> bool {
        matches!(self, Self::Json(e) if e.to_string().starts_with(CREDENTIAL_REFUSAL))
    }
}

impl From<serde_json::Error> for SpoolError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

type Result<T> = std::result::Result<T, SpoolError>;

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> SpoolError + '_ {
    move |source| SpoolError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishOutcome {
    Published,
    /// The same bytes were already published under this id: a safe retry.
    AlreadyPublished,
}

/// What `init` created, kept and refreshed. Existing files are never
/// rewritten, except the protocol guide when it is an unmodified copy of an
/// older version.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct InitReport {
    pub created: Vec<String>,
    pub kept: Vec<String>,
    /// Unmodified older copies replaced with the current version.
    pub refreshed: Vec<String>,
    /// Files that differ from what ax wrote (a person edited them, or a
    /// newer ax wrote them): kept as they are, and also listed in `kept`.
    pub modified: Vec<String>,
}

/// What [`Spool::refresh_protocol`] found in `protocol.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolGuide {
    /// It was missing and was written.
    Created,
    /// It is the current version.
    Current,
    /// It was an unmodified older version and was replaced.
    Refreshed,
    /// It differs from every version ax wrote, or is not a regular file: a
    /// person's edit, kept as it is.
    Modified,
    /// A newer ax wrote it: kept as it is.
    Newer,
}

/// FNV-1a 64 of `text` with CRLF read as LF.
fn fnv1a64(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.replace("\r\n", "\n").bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// blake3 hex of a guide body, with CRLF read as LF.
fn guide_hash(body: &str) -> String {
    blake3::hash(body.replace("\r\n", "\n").as_bytes())
        .to_hex()
        .to_string()
}

/// The guide as this ax writes it: the stamp line, then the template.
fn stamped_protocol() -> String {
    format!(
        "{PROTOCOL_STAMP_PREFIX}{PROTOCOL_VERSION} blake3:{} -->\n{PROTOCOL_MD}",
        guide_hash(PROTOCOL_MD)
    )
}

/// How the guide `text` relates to the one this ax ships.
fn protocol_state(text: &str) -> ProtocolGuide {
    let Some(rest) = text.strip_prefix(PROTOCOL_STAMP_PREFIX) else {
        let normalized = text.replace("\r\n", "\n");
        let fingerprint = (normalized.len(), fnv1a64(&normalized));
        return if LEGACY_PROTOCOLS.contains(&fingerprint) {
            ProtocolGuide::Refreshed
        } else {
            ProtocolGuide::Modified
        };
    };
    let Some((stamp, body)) = rest.split_once('\n') else {
        return ProtocolGuide::Modified;
    };
    let stamp = stamp.trim_end_matches('\r');
    let parsed = stamp
        .strip_suffix(" -->")
        .and_then(|s| s.split_once(" blake3:"))
        .and_then(|(version, hash)| version.parse::<u32>().ok().map(|v| (v, hash)));
    let Some((version, hash)) = parsed else {
        return ProtocolGuide::Modified;
    };
    if guide_hash(body) != hash {
        return ProtocolGuide::Modified;
    }
    if version > PROTOCOL_VERSION {
        return ProtocolGuide::Newer;
    }
    if version == PROTOCOL_VERSION
        && body.replace("\r\n", "\n") == PROTOCOL_MD.replace("\r\n", "\n")
    {
        ProtocolGuide::Current
    } else {
        ProtocolGuide::Refreshed
    }
}

/// A pending event that is complete and may be claimed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovered {
    pub event_id: String,
    pub has_ready_marker: bool,
}

/// An event one worker owns until it calls `complete` or `defer`.
#[derive(Debug)]
pub struct ClaimedEvent {
    pub event_id: String,
    pub bytes: Vec<u8>,
    token: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct ClaimFile {
    worker: String,
    token: String,
    claimed_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct ReasonFile {
    code: String,
    detail: String,
    decided_at: String,
}

/// Counts for `ax offline status` and the admin page.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct SpoolStatus {
    pub pending: usize,
    /// Pending events not ready yet (marker missing, or still being written).
    pub pending_incomplete: usize,
    pub processing: usize,
    pub synced: usize,
    pub rejected: usize,
    /// Every event in `conflicts/`: each waits for a person. Includes the
    /// `unauthorized` ones.
    pub conflicts: usize,
    /// Events in `conflicts/` whose receipt is `unauthorized`: current
    /// permissions denied them at import. Not applied, not retried
    /// automatically; a person retries or dismisses them.
    pub unauthorized: usize,
    /// Events applied to ax (receipt `accepted` or `already_imported`):
    /// those still archived in `synced/` and those `prune` removed since,
    /// whose receipts stay. `pending` is spooled and not applied yet.
    pub committed: usize,
    pub receipts: usize,
    /// Entries in `pending/` skipped because of their name or type.
    pub ignored: usize,
    pub oldest_pending_age_seconds: Option<u64>,
    pub storage_bytes: u64,
    pub storage_limit_bytes: u64,
    pub project_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Spool {
    root: PathBuf,
    limits: Limits,
}

impl Spool {
    /// `<project_root>/.ax/offline`.
    pub fn root_for(project_root: &Path) -> PathBuf {
        project_root.join(".ax").join("offline")
    }

    /// Open an existing spool without creating anything.
    pub fn open(project_root: &Path, limits: Limits) -> Result<Self> {
        let root = Self::root_for(project_root);
        ensure_real_dir(&root)?;
        Ok(Self { root, limits })
    }

    /// Create the spool folders, manifest, protocol guide and schemas that are
    /// missing. Existing files are kept as they are, except that a manifest
    /// with no project id receives `project_id`.
    pub fn init(
        project_root: &Path,
        project_id: Option<&str>,
        limits: Limits,
    ) -> Result<(Self, InitReport)> {
        let ax_dir = project_root.join(".ax");
        if ax_dir.exists() {
            ensure_real_dir(&ax_dir)?;
        } else {
            make_dir(&ax_dir)?;
        }
        let root = Self::root_for(project_root);
        let mut report = InitReport::default();
        if root.exists() {
            ensure_real_dir(&root)?;
        } else {
            make_dir(&root)?;
            report.created.push(".".into());
        }
        let spool = Self { root, limits };
        for dir in SpoolDir::ALL {
            let path = spool.dir(dir);
            if path.exists() {
                ensure_real_dir(&path)?;
            } else {
                make_dir(&path)?;
                report.created.push(format!("{}/", dir.name()));
            }
        }
        match spool.refresh_protocol()? {
            ProtocolGuide::Created => report.created.push("protocol.md".into()),
            ProtocolGuide::Current => report.kept.push("protocol.md".into()),
            ProtocolGuide::Refreshed => report.refreshed.push("protocol.md".into()),
            ProtocolGuide::Modified | ProtocolGuide::Newer => {
                report.kept.push("protocol.md".into());
                report.modified.push("protocol.md".into());
            }
        }
        let files: [(&str, &str); 3] = [
            ("schemas/event-v1.schema.json", EVENT_SCHEMA),
            ("schemas/receipt-v1.schema.json", RECEIPT_SCHEMA),
            ("schemas/snapshot-v1.schema.json", SNAPSHOT_SCHEMA),
        ];
        for (rel, body) in files {
            let path = spool.root.join(rel);
            if write_new(&path, body.as_bytes())? {
                report.created.push(rel.into());
            } else {
                report.kept.push(rel.into());
            }
        }
        match spool.manifest()? {
            None => {
                let manifest = Manifest::new(
                    project_id.map(str::to_string),
                    spool.limits.max_event_size_bytes,
                );
                let bytes = serde_json::to_vec_pretty(&manifest)?;
                if write_new(&spool.root.join("manifest.json"), &bytes)? {
                    report.created.push("manifest.json".into());
                } else {
                    report.kept.push("manifest.json".into());
                }
            }
            Some(_) => {
                if let Some(id) = project_id {
                    spool.set_project_id(id)?;
                }
                report.kept.push("manifest.json".into());
            }
        }
        Ok((spool, report))
    }

    /// Write `protocol.md` when it is missing, and replace it when it is an
    /// unmodified copy of an older version (its stamp, or a known unstamped
    /// version, says so). A copy a person edited, one a newer ax wrote, and
    /// anything that is not a regular file are kept as they are.
    pub fn refresh_protocol(&self) -> Result<ProtocolGuide> {
        let path = self.root.join("protocol.md");
        let current = stamped_protocol();
        let state = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(if write_new(&path, current.as_bytes())? {
                    ProtocolGuide::Created
                } else {
                    // Written by someone else just now.
                    ProtocolGuide::Current
                });
            }
            Err(_) => return Ok(ProtocolGuide::Modified),
            Ok(meta) if !meta.file_type().is_file() => return Ok(ProtocolGuide::Modified),
            Ok(_) => match read_regular(&path, 1024 * 1024)
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
            {
                Some(text) => protocol_state(&text),
                None => ProtocolGuide::Modified,
            },
        };
        if state == ProtocolGuide::Refreshed {
            self.write_atomic(&path, current.as_bytes())?;
        }
        Ok(state)
    }

    /// The same spool with no cap on how many events one discovery returns.
    pub(crate) fn unbounded(&self) -> Self {
        Self {
            root: self.root.clone(),
            limits: Limits {
                max_batch_size: usize::MAX,
                ..self.limits.clone()
            },
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    pub fn dir(&self, dir: SpoolDir) -> PathBuf {
        self.root.join(dir.name())
    }

    pub fn manifest(&self) -> Result<Option<Manifest>> {
        let path = self.root.join("manifest.json");
        match read_regular(&path, 64 * 1024) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(SpoolError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Record the project id in a manifest that has none. A manifest that
    /// already names a different project is never changed.
    pub fn set_project_id(&self, project_id: &str) -> Result<()> {
        let Some(mut manifest) = self.manifest()? else {
            let manifest = Manifest::new(Some(project_id.into()), self.limits.max_event_size_bytes);
            return self.write_atomic(
                &self.root.join("manifest.json"),
                &serde_json::to_vec_pretty(&manifest)?,
            );
        };
        match manifest.project_id.as_deref() {
            Some(existing) if existing == project_id => Ok(()),
            Some(_) => Err(SpoolError::ProjectMismatch),
            None => {
                manifest.project_id = Some(project_id.into());
                self.write_atomic(
                    &self.root.join("manifest.json"),
                    &serde_json::to_vec_pretty(&manifest)?,
                )
            }
        }
    }

    /// The project this spool belongs to: `<project>/.ax/offline`.
    pub fn project_root(&self) -> Option<&Path> {
        self.root.parent().and_then(Path::parent)
    }

    /// Whether the `transports` configuration of this spool's project
    /// forbids the offline transport (cached; see
    /// [`crate::config::load_transports`]).
    fn offline_forbidden(&self) -> bool {
        self.project_root()
            .is_some_and(|root| crate::config::offline_refusal(root).is_some())
    }

    fn enabled(&self) -> Result<Option<Manifest>> {
        let manifest = self.manifest()?;
        if manifest.as_ref().is_some_and(|m| !m.enabled) {
            return Err(SpoolError::Disabled);
        }
        Ok(manifest)
    }

    /// Publish an event atomically (SPEC.md section 4, mode `atomic`).
    ///
    /// An event that contains a credential is refused before anything is
    /// written ([`SpoolError::is_credential_refusal`]), with the detector
    /// that validation uses at import. [`Spool::publish_bytes`] does not
    /// scan: it carries bytes another writer already published (a remote
    /// upload), which validation quarantines with a receipt instead.
    ///
    /// Both refuse with [`SpoolError::TransportForbidden`] when the
    /// `transports` configuration of the project forbids the offline
    /// transport (OD-15).
    pub fn publish(&self, event: &Event) -> Result<PublishOutcome> {
        if event.publication != Publication::Atomic {
            let mut atomic = event.clone();
            atomic.publication = Publication::Atomic;
            return self.publish(&atomic);
        }
        if let Some(field) = crate::validate::find_event_credential(event) {
            return Err(SpoolError::credential(&field));
        }
        let bytes = serde_json::to_vec_pretty(event)?;
        self.publish_bytes(&event.event_id, &bytes)
    }

    /// Publish already-serialized event bytes under `event_id`.
    pub fn publish_bytes(&self, event_id: &str, bytes: &[u8]) -> Result<PublishOutcome> {
        if !is_valid_event_id(event_id) {
            return Err(SpoolError::InvalidEventId);
        }
        let size = bytes.len() as u64;
        if size > self.limits.max_event_size_bytes {
            return Err(SpoolError::TooLarge {
                size,
                limit: self.limits.max_event_size_bytes,
            });
        }
        self.enabled()?;
        if self.offline_forbidden() {
            return Err(SpoolError::TransportForbidden);
        }
        let pending = self.dir(SpoolDir::Pending);
        ensure_real_dir(&pending)?;
        let target = pending.join(format!("{event_id}.json"));
        if let Some(outcome) = existing_publication(&target, bytes)? {
            self.mark_ready_if_marker(event_id, bytes)?;
            return Ok(outcome);
        }
        let used = self.storage_bytes()?;
        if used + size > self.limits.max_storage_bytes {
            return Err(SpoolError::StoragePressure {
                used,
                needed: size,
                limit: self.limits.max_storage_bytes,
            });
        }
        let staging = self.dir(SpoolDir::Staging);
        ensure_real_dir(&staging)?;
        let tmp = staging.join(format!("{event_id}.{}.tmp", short_token()));
        write_synced(&tmp, bytes)?;
        let linked = link_no_clobber(&tmp, &target);
        let _ = fs::remove_file(&tmp);
        match linked {
            Ok(()) => {
                sync_dir(&pending);
                // Read back: the published file must hold exactly these bytes.
                let back = read_regular(&target, self.limits.max_event_size_bytes)?;
                if back != bytes {
                    return Err(SpoolError::Collision {
                        event_id: event_id.into(),
                    });
                }
                self.mark_ready_if_marker(event_id, bytes)?;
                Ok(PublishOutcome::Published)
            }
            Err(SpoolError::Io { source, .. }) if source.kind() == io::ErrorKind::AlreadyExists => {
                let outcome =
                    existing_publication(&target, bytes)?.ok_or(SpoolError::Collision {
                        event_id: event_id.into(),
                    })?;
                self.mark_ready_if_marker(event_id, bytes)?;
                Ok(outcome)
            }
            Err(e) => Err(e),
        }
    }

    /// Bytes published here are complete, whatever their `publication`
    /// says. An event declared `marker` (a file-only agent wrote it, and a
    /// remote upload carries its exact bytes) gets its ready marker too, so
    /// it is not left waiting for one. The event bytes are never changed:
    /// receipts are checked against their hash.
    fn mark_ready_if_marker(&self, event_id: &str, bytes: &[u8]) -> Result<()> {
        let declares_marker = serde_json::from_slice::<Value>(bytes)
            .ok()
            .and_then(|v| {
                v.get("publication")
                    .and_then(Value::as_str)
                    .map(|p| p == "marker")
            })
            .unwrap_or(false);
        if !declares_marker {
            return Ok(());
        }
        let marker = serde_json::to_vec(&crate::ReadyMarker::new(event_id))?;
        let path = self
            .dir(SpoolDir::Pending)
            .join(format!("{event_id}.ready.json"));
        write_new(&path, &marker)?;
        Ok(())
    }

    /// Up to `max_batch_size` pending events that are complete. Incomplete
    /// ones (marker missing, JSON still being written inside the grace period)
    /// are left alone; an unparseable event past the grace period is returned
    /// so the worker can reject it.
    pub fn discover(&self, now: SystemTime) -> Result<Vec<Discovered>> {
        let pending = self.dir(SpoolDir::Pending);
        ensure_real_dir(&pending)?;
        let mut found = Vec::new();
        for entry in fs::read_dir(&pending).map_err(io_at(&pending))? {
            if found.len() >= self.limits.max_batch_size {
                break;
            }
            let Ok(entry) = entry else { continue };
            let Some(event_id) = event_stem(&entry.file_name()) else {
                continue;
            };
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_file() {
                continue;
            }
            let marker = pending.join(format!("{event_id}.ready.json"));
            let has_ready_marker = marker_is_valid(&marker, &event_id);
            if has_ready_marker || self.is_complete_without_marker(&path, &meta, now) {
                found.push(Discovered {
                    event_id,
                    has_ready_marker,
                });
            }
        }
        Ok(found)
    }

    fn is_complete_without_marker(
        &self,
        path: &Path,
        meta: &fs::Metadata,
        now: SystemTime,
    ) -> bool {
        if meta.len() > self.limits.max_event_size_bytes {
            return true; // rejected as too large by the worker
        }
        let Ok(bytes) = fs::read(path) else {
            return false;
        };
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) => value.get("publication").and_then(Value::as_str) != Some("marker"),
            Err(_) => age(meta, now) >= self.limits.malformed_grace,
        }
    }

    /// True when `pending/` holds at least one entry. Cheap enough for
    /// preflight: it stops at the first directory entry.
    pub fn has_pending(&self) -> bool {
        fs::read_dir(self.dir(SpoolDir::Pending))
            .map(|mut it| it.next().is_some())
            .unwrap_or(false)
    }

    /// Take ownership of one pending event. `Ok(None)` means another worker
    /// owns it or it is gone; that is not an error.
    pub fn claim(&self, event_id: &str, worker: &str) -> Result<Option<ClaimedEvent>> {
        if !is_valid_event_id(event_id) {
            return Err(SpoolError::InvalidEventId);
        }
        let pending = self.dir(SpoolDir::Pending);
        let processing = self.dir(SpoolDir::Processing);
        ensure_real_dir(&pending)?;
        ensure_real_dir(&processing)?;
        let source = pending.join(format!("{event_id}.json"));
        let claimed = processing.join(format!("{event_id}.json"));
        let claim_path = processing.join(format!("{event_id}.claim.json"));
        match fs::symlink_metadata(&source) {
            Ok(meta) if meta.file_type().is_file() => {}
            Ok(_) => return Err(SpoolError::UnsafePath(source)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_at(&source)(e)),
        }
        // The claim file is the lock: exactly one worker creates it.
        let token = short_token();
        let claim = ClaimFile {
            worker: worker.chars().take(64).collect(),
            token: token.clone(),
            claimed_at: now_rfc3339(),
        };
        match create_new(&claim_path, &serde_json::to_vec(&claim)?) {
            Ok(()) => {}
            Err(SpoolError::Io { source, .. }) if source.kind() == io::ErrorKind::AlreadyExists => {
                return Ok(None)
            }
            Err(e) => return Err(e),
        }
        if claimed.exists() {
            // Left by a crashed worker; the stale-claim pass returns it.
            let _ = fs::remove_file(&claim_path);
            return Ok(None);
        }
        if let Err(e) = fs::rename(&source, &claimed) {
            let _ = fs::remove_file(&claim_path);
            if e.kind() == io::ErrorKind::NotFound {
                return Ok(None);
            }
            return Err(io_at(&source)(e));
        }
        let marker = pending.join(format!("{event_id}.ready.json"));
        if marker.exists() {
            let _ = fs::rename(&marker, processing.join(format!("{event_id}.ready.json")));
        }
        let bytes = match read_regular(&claimed, self.limits.max_event_size_bytes + 1) {
            Ok(bytes) => bytes,
            Err(e) => {
                let _ = fs::remove_file(&claim_path);
                return Err(e);
            }
        };
        Ok(Some(ClaimedEvent {
            event_id: event_id.into(),
            bytes,
            token,
        }))
    }

    fn owns(&self, claimed: &ClaimedEvent) -> bool {
        let path = self
            .dir(SpoolDir::Processing)
            .join(format!("{}.claim.json", claimed.event_id));
        fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<ClaimFile>(&b).ok())
            .is_some_and(|c| c.token == claimed.token)
    }

    /// Record the decision and move the event to `synced/`, `rejected/` or
    /// `conflicts/`. The receipt is written first, so a crash in between
    /// leaves an event that is replayed and recognised as already imported.
    pub fn complete(
        &self,
        claimed: ClaimedEvent,
        receipt: &Receipt,
        destination: SpoolDir,
        reason: Option<(RejectionCode, &str)>,
    ) -> Result<()> {
        assert!(
            matches!(
                destination,
                SpoolDir::Synced | SpoolDir::Rejected | SpoolDir::Conflicts
            ),
            "complete() only moves to synced, rejected or conflicts"
        );
        if !self.owns(&claimed) {
            return Ok(()); // the claim went stale and someone else owns it now
        }
        self.write_receipt(receipt)?;
        let processing = self.dir(SpoolDir::Processing);
        let dest_dir = self.dir(destination);
        ensure_real_dir(&dest_dir)?;
        let id = &claimed.event_id;
        if let Some((code, detail)) = reason {
            let file = ReasonFile {
                code: code.as_str().into(),
                detail: detail.into(),
                decided_at: now_rfc3339(),
            };
            self.write_atomic(
                &dest_dir.join(format!("{id}.reason.json")),
                &serde_json::to_vec_pretty(&file)?,
            )?;
        }
        move_keeping_both(
            &processing.join(format!("{id}.json")),
            &dest_dir.join(format!("{id}.json")),
        )?;
        let marker = processing.join(format!("{id}.ready.json"));
        if marker.exists() {
            move_keeping_both(&marker, &dest_dir.join(format!("{id}.ready.json")))?;
        }
        let _ = fs::remove_file(processing.join(format!("{id}.claim.json")));
        sync_dir(&dest_dir);
        Ok(())
    }

    /// Return the event to `pending/` for a later attempt and record why.
    pub fn defer(&self, claimed: ClaimedEvent, receipt: &Receipt) -> Result<()> {
        if !self.owns(&claimed) {
            return Ok(());
        }
        let mut receipt = receipt.clone();
        receipt.attempts = self
            .receipt(&claimed.event_id)?
            .map_or(1, |previous| previous.attempts.saturating_add(1));
        self.write_receipt(&receipt)?;
        self.return_to_pending(&claimed.event_id)?;
        Ok(())
    }

    fn return_to_pending(&self, id: &str) -> Result<()> {
        let processing = self.dir(SpoolDir::Processing);
        let pending = self.dir(SpoolDir::Pending);
        let event = processing.join(format!("{id}.json"));
        if event.exists() {
            move_keeping_both(&event, &pending.join(format!("{id}.json")))?;
        }
        let marker = processing.join(format!("{id}.ready.json"));
        if marker.exists() {
            move_keeping_both(&marker, &pending.join(format!("{id}.ready.json")))?;
        }
        let _ = fs::remove_file(processing.join(format!("{id}.claim.json")));
        Ok(())
    }

    /// Return claims older than `claim_timeout` to `pending/`. Returns how many
    /// events went back.
    pub fn release_stale_claims(&self, now: SystemTime) -> Result<usize> {
        let processing = self.dir(SpoolDir::Processing);
        ensure_real_dir(&processing)?;
        let mut released = 0;
        for entry in fs::read_dir(&processing).map_err(io_at(&processing))? {
            let Ok(entry) = entry else { continue };
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".claim.json")) else {
                continue;
            };
            if !is_valid_event_id(id) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if age(&meta, now) < self.limits.claim_timeout {
                continue;
            }
            let had_event = processing.join(format!("{id}.json")).exists();
            self.return_to_pending(id)?;
            if had_event {
                released += 1;
            }
        }
        // Events in processing with no claim at all (a crash between the
        // claim and its removal) go back too.
        for entry in fs::read_dir(&processing).map_err(io_at(&processing))? {
            let Ok(entry) = entry else { continue };
            let Some(id) = event_stem(&entry.file_name()) else {
                continue;
            };
            let claim = processing.join(format!("{id}.claim.json"));
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if !claim.exists() && age(&meta, now) >= self.limits.claim_timeout {
                self.return_to_pending(&id)?;
                released += 1;
            }
        }
        Ok(released)
    }

    pub fn receipt(&self, event_id: &str) -> Result<Option<Receipt>> {
        if !is_valid_event_id(event_id) {
            return Err(SpoolError::InvalidEventId);
        }
        let path = self
            .dir(SpoolDir::Receipts)
            .join(format!("{event_id}.json"));
        match read_regular(&path, 64 * 1024) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(SpoolError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    pub fn write_receipt(&self, receipt: &Receipt) -> Result<()> {
        if !is_valid_event_id(&receipt.event_id) {
            return Err(SpoolError::InvalidEventId);
        }
        let path = self
            .dir(SpoolDir::Receipts)
            .join(format!("{}.json", receipt.event_id));
        self.write_atomic(&path, &serde_json::to_vec_pretty(receipt)?)
    }

    /// Delete synced events whose receipt permits cleanup and whose file is
    /// older than `retention`. Never touches any other folder. Returns how
    /// many events were removed.
    pub fn prune(&self, now: SystemTime) -> Result<usize> {
        Ok(self.prune_with(now, self.limits.retention, false)?.len())
    }

    /// The synced events `prune` would delete with `retention`, deleting them
    /// unless `dry_run`. Returns their ids.
    pub fn prune_with(
        &self,
        now: SystemTime,
        retention: Duration,
        dry_run: bool,
    ) -> Result<Vec<String>> {
        let synced = self.dir(SpoolDir::Synced);
        ensure_real_dir(&synced)?;
        let mut removed = Vec::new();
        for entry in fs::read_dir(&synced).map_err(io_at(&synced))? {
            let Ok(entry) = entry else { continue };
            let Some(id) = event_stem(&entry.file_name()) else {
                continue;
            };
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if !meta.file_type().is_file() || age(&meta, now) < retention {
                continue;
            }
            let Ok(Some(receipt)) = self.receipt(&id) else {
                continue;
            };
            if !receipt.status.permits_cleanup() {
                continue;
            }
            if !dry_run {
                fs::remove_file(entry.path()).map_err(io_at(&entry.path()))?;
                let _ = fs::remove_file(synced.join(format!("{id}.ready.json")));
            }
            removed.push(id);
        }
        removed.sort();
        Ok(removed)
    }

    /// Move an event out of `rejected/` or `conflicts/`: back to `pending/`
    /// for another attempt, or from `conflicts/` to `rejected/` when a person
    /// dismisses it. The event bytes never change and nothing is deleted;
    /// the reason of the old folder is returned for the audit record. A
    /// `reason` is written next to the event at its destination.
    pub fn relocate(
        &self,
        event_id: &str,
        from: SpoolDir,
        to: SpoolDir,
        reason: Option<(&str, &str)>,
    ) -> Result<Option<String>> {
        if !is_valid_event_id(event_id) {
            return Err(SpoolError::InvalidEventId);
        }
        assert!(
            matches!(
                (from, to),
                (SpoolDir::Rejected | SpoolDir::Conflicts, SpoolDir::Pending)
                    | (SpoolDir::Conflicts, SpoolDir::Rejected)
            ),
            "relocate() moves rejected or conflicts to pending, or conflicts to rejected"
        );
        let from_dir = self.dir(from);
        let to_dir = self.dir(to);
        ensure_real_dir(&from_dir)?;
        ensure_real_dir(&to_dir)?;
        let src = from_dir.join(format!("{event_id}.json"));
        let meta = fs::symlink_metadata(&src).map_err(io_at(&src))?;
        if !meta.file_type().is_file() {
            return Err(SpoolError::UnsafePath(src));
        }
        let reason_path = from_dir.join(format!("{event_id}.reason.json"));
        let previous = read_regular(&reason_path, 64 * 1024)
            .ok()
            .and_then(|b| serde_json::from_slice::<ReasonFile>(&b).ok())
            .map(|r| r.code);
        if let Some((code, detail)) = reason {
            let file = ReasonFile {
                code: code.into(),
                detail: detail.into(),
                decided_at: now_rfc3339(),
            };
            self.write_atomic(
                &to_dir.join(format!("{event_id}.reason.json")),
                &serde_json::to_vec_pretty(&file)?,
            )?;
        }
        move_keeping_both(&src, &to_dir.join(format!("{event_id}.json")))?;
        let marker = from_dir.join(format!("{event_id}.ready.json"));
        if marker.exists() {
            move_keeping_both(&marker, &to_dir.join(format!("{event_id}.ready.json")))?;
        }
        let _ = fs::remove_file(&reason_path);
        sync_dir(&to_dir);
        Ok(previous)
    }

    /// The reason recorded next to an event in `rejected/` or `conflicts/`:
    /// `(code, detail)`. The detail names fields, never values.
    pub fn reason(&self, event_id: &str, dir: SpoolDir) -> Option<(String, String)> {
        if !is_valid_event_id(event_id) {
            return None;
        }
        let bytes = read_regular(
            &self.dir(dir).join(format!("{event_id}.reason.json")),
            64 * 1024,
        )
        .ok()?;
        let file: ReasonFile = serde_json::from_slice(&bytes).ok()?;
        Some((file.code, file.detail))
    }

    /// Append one line to `resolutions.jsonl`, the audit trail of manual
    /// retries, dismissals and authorizations.
    pub fn append_audit(&self, entry: &Value) -> Result<()> {
        let path = self.root.join(AUDIT_FILE);
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if !meta.file_type().is_file() {
                return Err(SpoolError::UnsafePath(path));
            }
        }
        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(io_at(&path))?;
        file.write_all(&line).map_err(io_at(&path))?;
        file.sync_all().map_err(io_at(&path))
    }

    pub fn status(&self, now: SystemTime) -> Result<SpoolStatus> {
        let mut status = SpoolStatus {
            storage_limit_bytes: self.limits.max_storage_bytes,
            project_id: self.manifest()?.and_then(|m| m.project_id),
            ..SpoolStatus::default()
        };
        let pending = self.dir(SpoolDir::Pending);
        let ready: std::collections::HashSet<String> = {
            // Count only what discovery would hand out, without the batch cap.
            let unbounded = Self {
                root: self.root.clone(),
                limits: Limits {
                    max_batch_size: usize::MAX,
                    ..self.limits.clone()
                },
            };
            unbounded
                .discover(now)?
                .into_iter()
                .map(|d| d.event_id)
                .collect()
        };
        for entry in fs::read_dir(&pending).map_err(io_at(&pending))? {
            let Ok(entry) = entry else { continue };
            let name = entry.file_name();
            if name.to_str().is_some_and(|n| n.ends_with(".ready.json")) {
                continue;
            }
            let Some(id) = event_stem(&name) else {
                status.ignored += 1;
                continue;
            };
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if !meta.file_type().is_file() {
                status.ignored += 1;
                continue;
            }
            if ready.contains(&id) {
                status.pending += 1;
            } else {
                status.pending_incomplete += 1;
            }
            let secs = age(&meta, now).as_secs();
            status.oldest_pending_age_seconds = Some(
                status
                    .oldest_pending_age_seconds
                    .map_or(secs, |o| o.max(secs)),
            );
        }
        status.processing = self.count_events(SpoolDir::Processing)?;
        status.synced = self.count_events(SpoolDir::Synced)?;
        status.rejected = self.count_events(SpoolDir::Rejected)?;
        status.conflicts = self.count_events(SpoolDir::Conflicts)?;
        status.unauthorized = self.count_unauthorized()?;
        status.receipts = self.count_events(SpoolDir::Receipts)?;
        status.committed = self.count_committed(status.receipts)?;
        status.storage_bytes = self.storage_bytes()?;
        Ok(status)
    }

    /// Events in `conflicts/` whose receipt says `unauthorized`. Reads only
    /// the receipts of that folder, which a person keeps small.
    fn count_unauthorized(&self) -> Result<usize> {
        let path = self.dir(SpoolDir::Conflicts);
        if !path.exists() {
            return Ok(0);
        }
        Ok(fs::read_dir(&path)
            .map_err(io_at(&path))?
            .filter_map(|e| e.ok())
            .filter_map(|e| event_stem(&e.file_name()))
            .filter(|id| {
                self.receipt(id)
                    .ok()
                    .flatten()
                    .is_some_and(|r| r.status == crate::model::ReceiptStatus::Unauthorized)
            })
            .count())
    }

    /// Events applied to ax, including those `prune` already removed from
    /// `synced/`: every receipt except the receipts of events that still
    /// wait or were set aside (`pending/`, `processing/`, `rejected/`,
    /// `conflicts/`). Receipts are never pruned, so the count does not drop
    /// after a prune (P04-R05-F09). Costs one `stat` per waiting event, no
    /// receipt is read.
    fn count_committed(&self, receipts: usize) -> Result<usize> {
        let receipt_dir = self.dir(SpoolDir::Receipts);
        let mut undecided = std::collections::HashSet::new();
        for dir in [
            SpoolDir::Pending,
            SpoolDir::Processing,
            SpoolDir::Rejected,
            SpoolDir::Conflicts,
        ] {
            let path = self.dir(dir);
            let Ok(entries) = fs::read_dir(&path) else {
                continue;
            };
            for entry in entries.flatten() {
                let Some(id) = event_stem(&entry.file_name()) else {
                    continue;
                };
                if receipt_dir.join(format!("{id}.json")).is_file() {
                    undecided.insert(id);
                }
            }
        }
        Ok(receipts.saturating_sub(undecided.len()))
    }

    fn count_events(&self, dir: SpoolDir) -> Result<usize> {
        let path = self.dir(dir);
        if !path.exists() {
            return Ok(0);
        }
        Ok(fs::read_dir(&path)
            .map_err(io_at(&path))?
            .filter_map(|e| e.ok())
            .filter(|e| event_stem(&e.file_name()).is_some())
            .count())
    }

    /// Bytes held by the lifecycle folders (not context or implementation).
    pub fn storage_bytes(&self) -> Result<u64> {
        let mut total = 0;
        for dir in [
            SpoolDir::Pending,
            SpoolDir::Staging,
            SpoolDir::Processing,
            SpoolDir::Synced,
            SpoolDir::Rejected,
            SpoolDir::Conflicts,
            SpoolDir::Receipts,
        ] {
            let path = self.dir(dir);
            let Ok(entries) = fs::read_dir(&path) else {
                continue;
            };
            for entry in entries.flatten() {
                if let Ok(meta) = fs::symlink_metadata(entry.path()) {
                    if meta.file_type().is_file() {
                        total += meta.len();
                    }
                }
            }
        }
        Ok(total)
    }

    /// Write a file inside the spool through `staging/` and a rename.
    pub fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        let staging = self.dir(SpoolDir::Staging);
        ensure_real_dir(&staging)?;
        let tmp = staging.join(format!("write.{}.tmp", short_token()));
        write_synced(&tmp, bytes)?;
        if let Err(e) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(io_at(path)(e));
        }
        if let Some(parent) = path.parent() {
            sync_dir(parent);
        }
        Ok(())
    }
}

/// The file name `<id>.json` of an event, or `None` for markers, claims,
/// reason files, temporary files and names that are not event ids.
fn event_stem(name: &std::ffi::OsStr) -> Option<String> {
    let name = name.to_str()?;
    let stem = name.strip_suffix(".json")?;
    if stem.ends_with(".ready") || stem.ends_with(".claim") || stem.ends_with(".reason") {
        return None;
    }
    is_valid_event_id(stem).then(|| stem.to_string())
}

fn marker_is_valid(path: &Path, event_id: &str) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() || meta.len() > 4096 {
        return false;
    }
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<ReadyMarker>(&b).ok())
        .is_some_and(|m| {
            m.protocol == crate::READY_PROTOCOL
                && m.schema_version == crate::SCHEMA_VERSION
                && m.event_id == event_id
        })
}

fn existing_publication(target: &Path, bytes: &[u8]) -> Result<Option<PublishOutcome>> {
    match fs::symlink_metadata(target) {
        Ok(meta) if meta.file_type().is_file() => {
            let existing = fs::read(target).map_err(io_at(target))?;
            if existing == bytes {
                Ok(Some(PublishOutcome::AlreadyPublished))
            } else {
                Err(SpoolError::Collision {
                    event_id: target
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default()
                        .into(),
                })
            }
        }
        Ok(_) => Err(SpoolError::UnsafePath(target.to_path_buf())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_at(target)(e)),
    }
}

fn age(meta: &fs::Metadata, now: SystemTime) -> Duration {
    meta.modified()
        .ok()
        .and_then(|m| now.duration_since(m).ok())
        .unwrap_or(Duration::ZERO)
}

fn short_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..16].to_string()
}

fn ensure_real_dir(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path).map_err(io_at(path))?;
    if meta.file_type().is_dir() {
        Ok(())
    } else {
        Err(SpoolError::UnsafePath(path.to_path_buf()))
    }
}

fn make_dir(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => ensure_real_dir(path),
        Err(e) => Err(io_at(path)(e)),
    }
}

fn open_new(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn create_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = open_new(path).map_err(io_at(path))?;
    file.write_all(bytes).map_err(io_at(path))?;
    file.sync_all().map_err(io_at(path))?;
    Ok(())
}

/// Create `path` with `bytes` unless it exists. True when it was created.
fn write_new(path: &Path, bytes: &[u8]) -> Result<bool> {
    match create_new(path, bytes) {
        Ok(()) => Ok(true),
        Err(SpoolError::Io { source, .. }) if source.kind() == io::ErrorKind::AlreadyExists => {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<()> {
    create_new(path, bytes)
}

fn read_regular(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path).map_err(io_at(path))?;
    if !meta.file_type().is_file() {
        return Err(SpoolError::UnsafePath(path.to_path_buf()));
    }
    let file = File::open(path).map_err(io_at(path))?;
    let mut bytes = Vec::new();
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(io_at(path))?;
    Ok(bytes)
}

/// Publish `src` at `dst` without ever replacing `dst`.
fn link_no_clobber(src: &Path, dst: &Path) -> Result<()> {
    match fs::hard_link(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(io_at(dst)(e)),
        // Filesystems without hard links: fall back to a checked rename.
        Err(_) => {
            if dst.exists() {
                return Err(io_at(dst)(io::Error::from(io::ErrorKind::AlreadyExists)));
            }
            fs::rename(src, dst).map_err(io_at(dst))
        }
    }
}

/// Move `src` to `dst`. When `dst` exists with the same bytes the source is
/// dropped; with other bytes the source is kept under a unique name next to
/// it. Nothing is overwritten.
fn move_keeping_both(src: &Path, dst: &Path) -> Result<()> {
    match link_no_clobber(src, dst) {
        Ok(()) => {
            fs::remove_file(src).map_err(io_at(src))?;
            Ok(())
        }
        Err(SpoolError::Io { source, .. }) if source.kind() == io::ErrorKind::AlreadyExists => {
            let same = fs::read(src).ok() == fs::read(dst).ok();
            if same {
                fs::remove_file(src).map_err(io_at(src))?;
                return Ok(());
            }
            let stem = dst
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("event.json")
                .to_string();
            let alt = dst.with_file_name(format!("{stem}.{}.kept", short_token()));
            fs::rename(src, &alt).map_err(io_at(&alt))
        }
        Err(SpoolError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Ok(dir) = File::open(path) {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

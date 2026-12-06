//! Operations behind `ax offline` and the `ax_offline` MCP tool (Phase F).
//!
//! One implementation for both front ends. Nothing here opens a database;
//! importing stays in the recovery engine. Payload text is never returned
//! when it holds something the credential check flags, and listings read
//! only the events they show, never the whole queue.

use std::collections::BTreeMap;
use std::fs;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use serde_json::{json, Value};

use crate::ids::is_valid_event_id;
use crate::model::{now_rfc3339, Event, Receipt, ReceiptStatus};
use crate::reconstruct::{reconstruct, SNAPSHOT_FILE};
use crate::spool::{ClaimedEvent, Spool, SpoolDir, SpoolError, AUDIT_FILE};
use crate::validate::{content_hash, find_credential, validate_event, RejectionCode};

type Result<T> = std::result::Result<T, SpoolError>;

/// The folders an event can be listed or found in.
pub const EVENT_FOLDERS: [SpoolDir; 5] = [
    SpoolDir::Pending,
    SpoolDir::Processing,
    SpoolDir::Conflicts,
    SpoolDir::Rejected,
    SpoolDir::Synced,
];

/// Parse a folder name given on the command line or to the MCP tool.
pub fn parse_folder(name: &str) -> Option<SpoolDir> {
    EVENT_FOLDERS.into_iter().find(|d| d.name() == name)
}

/// One row of `ax offline list`. Metadata only, no payload.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ListedEvent {
    pub event_id: String,
    pub folder: &'static str,
    pub event_type: Option<String>,
    pub stream_id: Option<String>,
    pub sequence: Option<u64>,
    pub created_at: Option<String>,
    pub size_bytes: u64,
    pub age_seconds: u64,
    pub receipt_status: Option<ReceiptStatus>,
    pub reason: Option<String>,
    pub attempts: Option<u32>,
    pub project_id: Option<String>,
    pub agent: Option<String>,
    pub session_id: Option<String>,
    pub turn_id: Option<String>,
    pub spec_id: Option<String>,
    pub plan_id: Option<String>,
    pub step_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Listing {
    pub folder: &'static str,
    /// Event files in the folder.
    pub total: usize,
    /// Events that match the filter among those scanned (`total` without one).
    pub matched: usize,
    /// True when the folder held more files than one filtered listing reads.
    pub scan_truncated: bool,
    pub events: Vec<ListedEvent>,
}

/// Most files one filtered listing reads; a bigger folder is reported as
/// `scan_truncated` instead of being read in full.
pub const MAX_FILTER_SCAN: usize = 5_000;

/// Narrow a listing to events with these exact values (admin page and
/// `ax_offline list`). Empty fields match everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListFilter {
    pub project_id: Option<String>,
    pub agent: Option<String>,
    pub session_id: Option<String>,
    pub turn_id: Option<String>,
    pub spec_id: Option<String>,
    pub plan_id: Option<String>,
    pub step_id: Option<String>,
    pub event_type: Option<String>,
    pub receipt_status: Option<String>,
}

impl ListFilter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn matches(&self, e: &ListedEvent) -> bool {
        fn eq(want: &Option<String>, have: &Option<String>) -> bool {
            want.as_deref().is_none_or(|w| have.as_deref() == Some(w))
        }
        let status = e
            .receipt_status
            .and_then(|s| serde_json::to_value(s).ok())
            .and_then(|v| v.as_str().map(str::to_string));
        eq(&self.project_id, &e.project_id)
            && eq(&self.agent, &e.agent)
            && eq(&self.session_id, &e.session_id)
            && eq(&self.turn_id, &e.turn_id)
            && eq(&self.spec_id, &e.spec_id)
            && eq(&self.plan_id, &e.plan_id)
            && eq(&self.step_id, &e.step_id)
            && eq(&self.event_type, &e.event_type)
            && eq(&self.receipt_status, &status)
    }
}

fn event_files(spool: &Spool, dir: SpoolDir) -> Vec<(String, fs::Metadata)> {
    let Ok(entries) = fs::read_dir(spool.dir(dir)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(stem) = name.strip_suffix(".json") else {
            continue;
        };
        if stem.ends_with(".ready") || stem.ends_with(".claim") || stem.ends_with(".reason") {
            continue;
        }
        if !is_valid_event_id(stem) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.file_type().is_file() {
            out.push((stem.to_string(), meta));
        }
    }
    out
}

fn age_of(meta: &fs::Metadata, now: SystemTime) -> u64 {
    meta.modified()
        .ok()
        .and_then(|m| now.duration_since(m).ok())
        .unwrap_or_default()
        .as_secs()
}

fn read_event(spool: &Spool, dir: SpoolDir, id: &str) -> Option<(Vec<u8>, Option<Event>)> {
    let path = spool.dir(dir).join(format!("{id}.json"));
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > spool.limits().max_event_size_bytes {
        return Some((Vec::new(), None));
    }
    let bytes = fs::read(&path).ok()?;
    let event = serde_json::from_slice::<Event>(&bytes).ok();
    Some((bytes, event))
}

/// The oldest `limit` events of `dir` (pending: in apply order is not
/// knowable without reading all; oldest first is what an operator needs).
pub fn list(spool: &Spool, dir: SpoolDir, limit: usize, now: SystemTime) -> Result<Listing> {
    list_filtered(spool, dir, limit, now, &ListFilter::default())
}

fn listed(
    spool: &Spool,
    dir: SpoolDir,
    id: String,
    meta: &fs::Metadata,
    now: SystemTime,
) -> ListedEvent {
    let event = read_event(spool, dir, &id).and_then(|(_, e)| e);
    let receipt = spool.receipt(&id).ok().flatten();
    let reason = spool
        .reason(&id, dir)
        .map(|(code, _)| code)
        .or_else(|| receipt.as_ref().and_then(|r| r.reason.clone()));
    let refs = event
        .as_ref()
        .and_then(|e| e.references.clone())
        .unwrap_or_default();
    ListedEvent {
        event_id: id,
        folder: dir.name(),
        event_type: event.as_ref().map(|e| e.event_type.clone()),
        stream_id: event.as_ref().map(|e| e.stream_id.clone()),
        sequence: event.as_ref().map(|e| e.sequence),
        created_at: event.as_ref().and_then(|e| e.created_at.clone()),
        size_bytes: meta.len(),
        age_seconds: age_of(meta, now),
        receipt_status: receipt.as_ref().map(|r| r.status),
        attempts: receipt.as_ref().map(|r| r.attempts),
        reason,
        project_id: event.as_ref().map(|e| e.project_id.clone()),
        agent: event.as_ref().map(|e| e.source.agent.clone()),
        session_id: event.as_ref().and_then(|e| e.session_id.clone()),
        turn_id: event.as_ref().and_then(|e| e.turn_id.clone()),
        spec_id: refs.spec_id,
        plan_id: refs.plan_id,
        step_id: refs.step_id,
    }
}

/// [`list`] narrowed by `filter`. Without a filter only the shown events
/// are read; with one at most [`MAX_FILTER_SCAN`] files, oldest first.
pub fn list_filtered(
    spool: &Spool,
    dir: SpoolDir,
    limit: usize,
    now: SystemTime,
    filter: &ListFilter,
) -> Result<Listing> {
    let mut files = event_files(spool, dir);
    let total = files.len();
    files.sort_by(|a, b| {
        age_of(&b.1, now)
            .cmp(&age_of(&a.1, now))
            .then(a.0.cmp(&b.0))
    });
    if filter.is_empty() {
        files.truncate(limit);
        let events = files
            .into_iter()
            .map(|(id, meta)| listed(spool, dir, id, &meta, now))
            .collect();
        return Ok(Listing {
            folder: dir.name(),
            total,
            matched: total,
            scan_truncated: false,
            events,
        });
    }
    let scan_truncated = files.len() > MAX_FILTER_SCAN;
    files.truncate(MAX_FILTER_SCAN);
    let mut matched = 0;
    let mut events = Vec::new();
    for (id, meta) in files {
        let row = listed(spool, dir, id, &meta, now);
        if filter.matches(&row) {
            matched += 1;
            if events.len() < limit {
                events.push(row);
            }
        }
    }
    Ok(Listing {
        folder: dir.name(),
        total,
        matched,
        scan_truncated,
        events,
    })
}

/// Everything known about one event. `payload` is withheld when it holds a
/// credential; `payload_keys` then still says what it contained.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Inspection {
    pub event_id: String,
    pub folder: &'static str,
    pub size_bytes: u64,
    pub content_hash: String,
    /// The envelope without `payload`; `None` when the file does not parse.
    pub envelope: Option<Value>,
    pub payload: Option<Value>,
    pub payload_keys: Vec<String>,
    pub payload_withheld: Option<String>,
    pub receipt: Option<Receipt>,
    pub reason: Option<(String, String)>,
}

/// Find `event_id` in any lifecycle folder.
pub fn inspect(spool: &Spool, event_id: &str) -> Result<Option<Inspection>> {
    if !is_valid_event_id(event_id) {
        return Err(SpoolError::InvalidEventId);
    }
    for dir in EVENT_FOLDERS {
        let Some((bytes, _)) = read_event(spool, dir, event_id) else {
            continue;
        };
        let value: Option<Value> = serde_json::from_slice(&bytes).ok();
        let mut envelope = value.clone();
        let payload = envelope
            .as_mut()
            .and_then(|v| v.as_object_mut())
            .and_then(|o| o.remove("payload"));
        let payload_keys = payload
            .as_ref()
            .and_then(Value::as_object)
            .map(|o| {
                let mut keys: Vec<String> = o.keys().cloned().collect();
                keys.sort();
                keys
            })
            .unwrap_or_default();
        let withheld = value.as_ref().and_then(find_credential);
        return Ok(Some(Inspection {
            event_id: event_id.to_string(),
            folder: dir.name(),
            size_bytes: bytes.len() as u64,
            content_hash: content_hash(&bytes),
            envelope: if withheld.is_some() { None } else { envelope },
            payload: if withheld.is_some() { None } else { payload },
            payload_keys,
            payload_withheld: withheld.map(|path| format!("credential at {path}")),
            receipt: spool.receipt(event_id)?,
            reason: spool.reason(event_id, dir),
        }));
    }
    Ok(None)
}

/// The result of checking one pending event without importing it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ValidationResult {
    pub event_id: String,
    pub valid: bool,
    pub event_type: Option<String>,
    pub code: Option<&'static str>,
    pub detail: Option<String>,
}

/// Check up to `limit` pending events against the manifest, changing nothing.
pub fn validate_pending(spool: &Spool, limit: usize) -> Result<Vec<ValidationResult>> {
    let manifest_project = spool.manifest()?.and_then(|m| m.project_id);
    let mut files = event_files(spool, SpoolDir::Pending);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.truncate(limit);
    let mut out = Vec::new();
    for (id, meta) in files {
        let bytes = if meta.len() > spool.limits().max_event_size_bytes {
            vec![0; (spool.limits().max_event_size_bytes + 1) as usize]
        } else {
            fs::read(spool.dir(SpoolDir::Pending).join(format!("{id}.json"))).unwrap_or_default()
        };
        out.push(
            match validate_event(&bytes, &id, manifest_project.as_deref(), spool.limits()) {
                Ok(v) => ValidationResult {
                    event_id: id,
                    valid: true,
                    event_type: Some(v.event_type.as_str().to_string()),
                    code: None,
                    detail: None,
                },
                Err(r) => ValidationResult {
                    event_id: id,
                    valid: false,
                    event_type: None,
                    code: Some(r.code.as_str()),
                    detail: Some(r.detail),
                },
            },
        );
    }
    Ok(out)
}

/// What a person decided about a conflict or a rejected event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// Back to `pending/` for another attempt (after the cause was fixed).
    Retry,
    /// Keep ax as it is: the conflict moves to `rejected/` with reason
    /// `dismissed`. The event file is kept.
    Dismiss,
}

impl Resolution {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "retry" => Some(Self::Retry),
            "dismiss" => Some(Self::Dismiss),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Retry => "retry",
            Self::Dismiss => "dismiss",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Resolved {
    pub event_id: String,
    pub from: &'static str,
    pub to: &'static str,
    pub previous_reason: Option<String>,
}

fn locate(spool: &Spool, event_id: &str, among: &[SpoolDir]) -> Option<SpoolDir> {
    among
        .iter()
        .copied()
        .find(|d| spool.dir(*d).join(format!("{event_id}.json")).is_file())
}

/// Apply a resolution to one event in `conflicts/` (or, for retry, also
/// `rejected/`) and record it in the audit trail with `actor` and `note`.
pub fn resolve(
    spool: &Spool,
    event_id: &str,
    resolution: Resolution,
    actor: &str,
    note: Option<&str>,
) -> Result<Resolved> {
    if !is_valid_event_id(event_id) {
        return Err(SpoolError::InvalidEventId);
    }
    let among: &[SpoolDir] = match resolution {
        Resolution::Retry => &[SpoolDir::Conflicts, SpoolDir::Rejected],
        Resolution::Dismiss => &[SpoolDir::Conflicts],
    };
    let Some(from) = locate(spool, event_id, among) else {
        return Err(SpoolError::Io {
            path: spool.root().join(event_id),
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "no event {event_id} in {}",
                    among
                        .iter()
                        .map(|d| d.name())
                        .collect::<Vec<_>>()
                        .join(" or ")
                ),
            ),
        });
    };
    let to = match resolution {
        Resolution::Retry => SpoolDir::Pending,
        Resolution::Dismiss => SpoolDir::Rejected,
    };
    let reason = match resolution {
        Resolution::Dismiss => Some(("dismissed", note.unwrap_or("dismissed by a person"))),
        Resolution::Retry => None,
    };
    let previous = spool.relocate(event_id, from, to, reason)?;
    spool.append_audit(&json!({
        "event_id": event_id,
        "action": resolution.as_str(),
        "from": from.name(),
        "to": to.name(),
        "previous_reason": previous,
        "actor": actor,
        "note": note,
        "at": now_rfc3339(),
    }))?;
    Ok(Resolved {
        event_id: event_id.to_string(),
        from: from.name(),
        to: to.name(),
        previous_reason: previous,
    })
}

/// Retry every event of `from` (`rejected` or `conflicts`), at most `limit`.
pub fn retry_all(
    spool: &Spool,
    from: SpoolDir,
    limit: usize,
    actor: &str,
) -> Result<Vec<Resolved>> {
    let mut ids: Vec<String> = event_files(spool, from)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    ids.sort();
    ids.truncate(limit);
    ids.iter()
        .map(|id| resolve(spool, id, Resolution::Retry, actor, None))
        .collect()
}

/// One observation of `ax offline doctor`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Finding {
    /// `ok`, `info`, `warn` or `error`.
    pub level: &'static str,
    pub code: &'static str,
    pub detail: String,
}

fn finding(level: &'static str, code: &'static str, detail: impl Into<String>) -> Finding {
    Finding {
        level,
        code,
        detail: detail.into(),
    }
}

/// Health of the spool. `database_project` is the id of the ax database the
/// caller would import into, when it has one.
pub fn doctor(spool: &Spool, database_project: Option<&str>, now: SystemTime) -> Vec<Finding> {
    let mut out = Vec::new();
    for dir in SpoolDir::ALL {
        let path = spool.dir(dir);
        match fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_dir() => {}
            Ok(_) => out.push(finding(
                "error",
                "unsafe_path",
                format!("{}/ is not a real folder", dir.name()),
            )),
            Err(_) => out.push(finding(
                "warn",
                "missing_folder",
                format!("{}/ is missing; the next sync creates it", dir.name()),
            )),
        }
    }
    match spool.manifest() {
        Ok(None) => out.push(finding("warn", "no_manifest", "manifest.json is missing")),
        Ok(Some(m)) => {
            if !m.enabled {
                out.push(finding(
                    "warn",
                    "disabled",
                    "the manifest disables offline persistence",
                ));
            }
            match (m.project_id.as_deref(), database_project) {
                (None, _) => out.push(finding(
                    "warn",
                    "project_unresolved",
                    "the manifest has no project id yet; events wait until ax opens the project",
                )),
                (Some(a), Some(b)) if a != b => out.push(finding(
                    "error",
                    "project_mismatch",
                    format!(
                        "the manifest names project {a}, this database is {b}; nothing is imported"
                    ),
                )),
                _ => {}
            }
        }
        Err(e) => out.push(finding("error", "manifest_unreadable", e.to_string())),
    }
    match spool.status(now) {
        Ok(s) => {
            let limit = s.storage_limit_bytes.max(1);
            let pct = s.storage_bytes.saturating_mul(100) / limit;
            if pct >= 100 {
                out.push(finding(
                    "error",
                    "storage_full",
                    format!(
                        "{} of {} bytes used; publishing fails",
                        s.storage_bytes, limit
                    ),
                ));
            } else if pct >= 80 {
                out.push(finding(
                    "warn",
                    "storage_pressure",
                    format!("{pct}% of the spool limit used"),
                ));
            }
            if s.oldest_pending_age_seconds.is_some_and(|a| a > 86_400) {
                out.push(finding(
                    "warn",
                    "old_pending",
                    format!(
                        "the oldest pending event waits {} hours",
                        s.oldest_pending_age_seconds.unwrap_or(0) / 3600
                    ),
                ));
            }
            if s.pending_incomplete > 0 {
                out.push(finding(
                    "info",
                    "incomplete_pending",
                    format!(
                        "{} pending events are not complete yet",
                        s.pending_incomplete
                    ),
                ));
            }
            if s.conflicts > 0 {
                out.push(finding(
                    "warn",
                    "conflicts",
                    format!(
                        "{} conflicts wait for a person: ax offline conflicts",
                        s.conflicts
                    ),
                ));
            }
            if s.rejected > 0 {
                out.push(finding(
                    "warn",
                    "rejected",
                    format!("{} rejected events: ax offline list rejected", s.rejected),
                ));
            }
            if s.ignored > 0 {
                out.push(finding(
                    "info",
                    "ignored_files",
                    format!("{} files in pending/ are not events", s.ignored),
                ));
            }
        }
        Err(e) => out.push(finding("error", "status_unreadable", e.to_string())),
    }
    let timeout = spool.limits().claim_timeout;
    let stale = event_files(spool, SpoolDir::Processing)
        .into_iter()
        .filter(|(_, m)| Duration::from_secs(age_of(m, now)) >= timeout)
        .count();
    if stale > 0 {
        out.push(finding("warn", "stale_claims", format!("{stale} events in processing/ are past the claim timeout; the next sync returns them")));
    }
    match reconstruct(spool, now) {
        Ok(r) if r.snapshot.is_none() => out.push(finding(
            "info",
            "no_snapshot",
            format!("no context/{SNAPSHOT_FILE} yet"),
        )),
        Ok(r) if r.stale => out.push(finding(
            "warn",
            "stale_snapshot",
            "the context snapshot is past valid_until",
        )),
        Ok(_) => {}
        Err(e) => out.push(finding("warn", "snapshot_unreadable", e.to_string())),
    }
    if let Ok(text) = fs::read_to_string(spool.root().join("protocol.md")) {
        if !text.contains("## 6.") {
            out.push(finding(
                "info",
                "old_protocol",
                "protocol.md predates the context snapshot section; it is kept as it is",
            ));
        }
    }
    if out.iter().all(|f| f.level == "info") {
        out.insert(0, finding("ok", "healthy", "the spool is healthy"));
    }
    out
}

/// What one upload to a remote ax did.
#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct UploadReport {
    pub sent: usize,
    pub batches: usize,
    pub accepted: usize,
    pub already_imported: usize,
    pub deferred: usize,
    pub conflicts: usize,
    pub rejected: usize,
    /// Denied by the server's permissions at import (receipt
    /// `unauthorized`). Kept in `conflicts/` for review as the local engine
    /// does, never retried automatically; not counted in `conflicts`.
    pub unauthorized: usize,
    /// Events the server answered without a usable receipt; kept pending.
    pub unanswered: usize,
    /// The transport error that stopped the upload; claimed events went back.
    pub failed: Option<String>,
}

/// Client side of a remote import (SPEC.md section 5.3). The client reads its
/// own spool, sends bounded batches through `send`, and applies the receipts
/// the server returns, exactly as the local engine would. When `send` fails,
/// every claimed event goes back to `pending/`: the server is idempotent per
/// event id and content hash, so resending after a lost answer is safe.
///
/// While the `transports` configuration of the spool's project forbids the
/// offline transport, nothing is claimed or sent: the events stay pending
/// and [`UploadReport::failed`] gives the reason (OD-15).
pub async fn upload<F, Fut>(
    spool: &Spool,
    worker: &str,
    max_events: usize,
    mut send: F,
) -> Result<UploadReport>
where
    F: FnMut(Vec<(String, String)>) -> Fut,
    Fut: std::future::Future<Output = std::result::Result<Vec<Receipt>, String>>,
{
    let mut report = UploadReport::default();
    if let Some(refusal) = spool
        .project_root()
        .and_then(crate::config::offline_refusal)
    {
        report.failed = Some(refusal);
        return Ok(report);
    }
    spool.release_stale_claims(SystemTime::now())?;
    let manifest_project = spool.manifest()?.and_then(|m| m.project_id);
    let batch_size = spool.limits().max_batch_size.max(1);
    // Each event is tried once per upload: a deferred one goes back to
    // `pending/` and must not be picked up again in the same run.
    let mut seen = std::collections::HashSet::new();
    let unbounded = spool.unbounded();
    loop {
        if report.sent >= max_events {
            break;
        }
        let found = unbounded.discover(SystemTime::now())?;
        let mut batch: Vec<ClaimedEvent> = Vec::new();
        for d in found {
            if batch.len() >= batch_size || report.sent + batch.len() >= max_events {
                break;
            }
            if !seen.insert(d.event_id.clone()) {
                continue;
            }
            if let Some(claimed) = spool.claim(&d.event_id, worker)? {
                batch.push(claimed);
            }
        }
        if batch.is_empty() {
            break;
        }
        // Events the server could never accept are decided here, as the
        // local engine would, instead of being sent.
        let mut outgoing = Vec::new();
        let mut waiting = Vec::new();
        for claimed in batch {
            let hash = content_hash(&claimed.bytes);
            match validate_event(
                &claimed.bytes,
                &claimed.event_id,
                manifest_project.as_deref(),
                spool.limits(),
            ) {
                Err(r) if r.code == RejectionCode::ProjectIdentityUnresolved => {
                    let mut receipt =
                        Receipt::new(&claimed.event_id, "", ReceiptStatus::Deferred, &hash);
                    receipt.reason = Some(r.code.as_str().into());
                    spool.defer(claimed, &receipt)?;
                    report.deferred += 1;
                }
                Err(r) => {
                    let mut receipt = Receipt::new(
                        &claimed.event_id,
                        manifest_project.clone().unwrap_or_default(),
                        r.code.receipt_status(),
                        &hash,
                    );
                    receipt.reason = Some(r.code.as_str().into());
                    spool.complete(
                        claimed,
                        &receipt,
                        SpoolDir::Rejected,
                        Some((r.code, &r.detail)),
                    )?;
                    report.rejected += 1;
                }
                Ok(_) => match String::from_utf8(claimed.bytes.clone()) {
                    Ok(text) => {
                        outgoing.push((claimed.event_id.clone(), text));
                        waiting.push((claimed, hash));
                    }
                    Err(_) => unreachable!("validated events are UTF-8"),
                },
            }
        }
        if outgoing.is_empty() {
            continue;
        }
        report.batches += 1;
        report.sent += outgoing.len();
        let receipts = match send(outgoing).await {
            Ok(r) => r,
            Err(e) => {
                for (claimed, hash) in waiting {
                    let mut receipt =
                        Receipt::new(&claimed.event_id, "", ReceiptStatus::Deferred, &hash);
                    receipt.reason = Some("remote_unreachable".into());
                    spool.defer(claimed, &receipt)?;
                }
                report.failed = Some(e);
                break;
            }
        };
        let mut by_id: BTreeMap<String, Receipt> = receipts
            .into_iter()
            .map(|r| (r.event_id.clone(), r))
            .collect();
        for (claimed, hash) in waiting {
            match by_id.remove(&claimed.event_id) {
                Some(receipt) if receipt.content_hash == hash => {
                    let dest = match receipt.status {
                        ReceiptStatus::Accepted => {
                            report.accepted += 1;
                            Some(SpoolDir::Synced)
                        }
                        ReceiptStatus::AlreadyImported => {
                            report.already_imported += 1;
                            Some(SpoolDir::Synced)
                        }
                        ReceiptStatus::Conflict => {
                            report.conflicts += 1;
                            Some(SpoolDir::Conflicts)
                        }
                        // As the local engine: pending review in
                        // `conflicts/`, not rejected. Permissions may change;
                        // a person retries or dismisses it.
                        ReceiptStatus::Unauthorized => {
                            report.unauthorized += 1;
                            Some(SpoolDir::Conflicts)
                        }
                        ReceiptStatus::Deferred => {
                            report.deferred += 1;
                            None
                        }
                        ReceiptStatus::Rejected
                        | ReceiptStatus::UnsupportedVersion
                        | ReceiptStatus::InvalidProject => {
                            report.rejected += 1;
                            Some(SpoolDir::Rejected)
                        }
                    };
                    match dest {
                        Some(dir) => spool.complete(claimed, &receipt, dir, None)?,
                        None => spool.defer(claimed, &receipt)?,
                    }
                }
                _ => {
                    let mut receipt =
                        Receipt::new(&claimed.event_id, "", ReceiptStatus::Deferred, &hash);
                    receipt.reason = Some("no_remote_receipt".into());
                    spool.defer(claimed, &receipt)?;
                    report.unanswered += 1;
                }
            }
        }
    }
    Ok(report)
}

/// `resolutions.jsonl` lines, newest last, at most `limit`.
pub fn audit_trail(spool: &Spool, limit: usize) -> Vec<Value> {
    let Ok(text) = fs::read_to_string(spool.root().join(AUDIT_FILE)) else {
        return Vec::new();
    };
    let lines: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let skip = lines.len().saturating_sub(limit);
    lines.into_iter().skip(skip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EventType;
    use crate::Limits;

    fn spool() -> (tempfile::TempDir, Spool) {
        let dir = tempfile::tempdir().unwrap();
        let (spool, _) = Spool::init(dir.path(), Some("p"), Limits::default()).unwrap();
        (dir, spool)
    }

    fn event(n: u64, payload: Value) -> Event {
        Event::new(
            EventType::DecisionRecorded,
            "p",
            "offline:s",
            n,
            "agent",
            payload,
        )
    }

    /// Move an event from pending to `dir` the way the engine does.
    fn decide(spool: &Spool, e: &Event, dir: SpoolDir, status: ReceiptStatus, reason: &str) {
        let claimed = spool.claim(&e.event_id, "w").unwrap().unwrap();
        let mut receipt = Receipt::new(&e.event_id, "p", status, content_hash(&claimed.bytes));
        receipt.reason = Some(reason.into());
        spool.complete(claimed, &receipt, dir, None).unwrap();
    }

    #[test]
    fn list_shows_metadata_without_payload_and_is_bounded() {
        let (_d, spool) = spool();
        for n in 0..5 {
            spool
                .publish(&event(n, json!({"body": "secret plan"})))
                .unwrap();
        }
        let listing = list(&spool, SpoolDir::Pending, 2, SystemTime::now()).unwrap();
        assert_eq!(listing.total, 5);
        assert_eq!(listing.events.len(), 2);
        let text = serde_json::to_string(&listing).unwrap();
        assert!(!text.contains("secret plan"));
        assert_eq!(
            listing.events[0].event_type.as_deref(),
            Some("decision.recorded")
        );
    }

    #[test]
    fn a_filter_narrows_the_listing_to_matching_events() {
        let (_d, spool) = spool();
        for n in 0..4 {
            let mut e = event(n, json!({"body": "b"}));
            e.session_id = Some(if n % 2 == 0 { "s-even" } else { "s-odd" }.into());
            e.references = Some(crate::References {
                plan_id: Some("plan-1".into()),
                ..Default::default()
            });
            spool.publish(&e).unwrap();
        }
        let filter = ListFilter {
            session_id: Some("s-even".into()),
            plan_id: Some("plan-1".into()),
            ..Default::default()
        };
        let listing =
            list_filtered(&spool, SpoolDir::Pending, 1, SystemTime::now(), &filter).unwrap();
        assert_eq!(
            (listing.total, listing.matched, listing.events.len()),
            (4, 2, 1)
        );
        assert_eq!(listing.events[0].session_id.as_deref(), Some("s-even"));
        assert_eq!(listing.events[0].agent.as_deref(), Some("agent"));
        let none = ListFilter {
            event_type: Some("memory.deleted".into()),
            ..Default::default()
        };
        assert_eq!(
            list_filtered(&spool, SpoolDir::Pending, 10, SystemTime::now(), &none)
                .unwrap()
                .matched,
            0
        );
    }

    #[test]
    fn inspect_withholds_a_payload_with_a_credential() {
        let (_d, spool) = spool();
        let clean = event(0, json!({"body": "use the cache"}));
        spool.publish(&clean).unwrap();
        let found = inspect(&spool, &clean.event_id).unwrap().unwrap();
        assert_eq!(found.folder, "pending");
        assert_eq!(found.payload.unwrap()["body"], "use the cache");
        // A rejected event that carried a credential: shown by keys only.
        let leaky = event(
            1,
            json!({"body": "x", "api_key": "sk-live-1234567890abcdef"}),
        );
        std::fs::write(
            spool
                .dir(SpoolDir::Rejected)
                .join(format!("{}.json", leaky.event_id)),
            serde_json::to_vec(&leaky).unwrap(),
        )
        .unwrap();
        let found = inspect(&spool, &leaky.event_id).unwrap().unwrap();
        assert!(found.payload.is_none() && found.envelope.is_none());
        assert!(found
            .payload_withheld
            .as_deref()
            .unwrap()
            .contains("api_key"));
        assert_eq!(
            found.payload_keys,
            vec!["api_key".to_string(), "body".to_string()]
        );
        assert!(!serde_json::to_string(&found).unwrap().contains("sk-live"));
        assert!(inspect(&spool, "missing").unwrap().is_none());
        assert!(inspect(&spool, "../x").is_err());
    }

    #[test]
    fn validate_reports_without_moving_anything() {
        let (_d, spool) = spool();
        let good = event(0, json!({"body": "ok"}));
        let bad = event(1, json!({}));
        spool.publish(&good).unwrap();
        spool.publish(&bad).unwrap();
        let results = validate_pending(&spool, 10).unwrap();
        assert_eq!(results.len(), 2);
        let bad_result = results.iter().find(|r| r.event_id == bad.event_id).unwrap();
        assert!(!bad_result.valid);
        assert_eq!(bad_result.code, Some("invalid_payload"));
        assert_eq!(spool.status(SystemTime::now()).unwrap().pending, 2);
    }

    #[test]
    fn a_conflict_is_retried_or_dismissed_with_an_audit_record() {
        let (_d, spool) = spool();
        let a = event(0, json!({"body": "a"}));
        let b = event(1, json!({"body": "b"}));
        spool.publish(&a).unwrap();
        spool.publish(&b).unwrap();
        decide(
            &spool,
            &a,
            SpoolDir::Conflicts,
            ReceiptStatus::Conflict,
            "stale_revision",
        );
        decide(
            &spool,
            &b,
            SpoolDir::Conflicts,
            ReceiptStatus::Conflict,
            "memory_id_taken",
        );

        let r = resolve(&spool, &a.event_id, Resolution::Retry, "cli", None).unwrap();
        assert_eq!((r.from, r.to), ("conflicts", "pending"));
        assert!(spool
            .dir(SpoolDir::Pending)
            .join(format!("{}.json", a.event_id))
            .is_file());

        let r = resolve(
            &spool,
            &b.event_id,
            Resolution::Dismiss,
            "cli",
            Some("kept the newer memory"),
        )
        .unwrap();
        assert_eq!(r.to, "rejected");
        assert_eq!(
            spool.reason(&b.event_id, SpoolDir::Rejected).unwrap().0,
            "dismissed"
        );
        // Dismissing is only for conflicts, and the file is still there.
        assert!(resolve(&spool, &b.event_id, Resolution::Dismiss, "cli", None).is_err());
        assert!(inspect(&spool, &b.event_id).unwrap().is_some());

        let trail = audit_trail(&spool, 10);
        assert_eq!(trail.len(), 2);
        assert_eq!(trail[1]["action"], "dismiss");
        assert_eq!(trail[1]["note"], "kept the newer memory");
    }

    #[test]
    fn prune_dry_run_lists_only_acknowledged_events() {
        let (_d, spool) = spool();
        let a = event(0, json!({"body": "a"}));
        let b = event(1, json!({"body": "b"}));
        spool.publish(&a).unwrap();
        spool.publish(&b).unwrap();
        decide(&spool, &a, SpoolDir::Synced, ReceiptStatus::Accepted, "ok");
        decide(&spool, &b, SpoolDir::Synced, ReceiptStatus::Conflict, "odd");
        let now = SystemTime::now() + Duration::from_secs(10);
        let would = spool.prune_with(now, Duration::ZERO, true).unwrap();
        assert_eq!(would, vec![a.event_id.clone()]);
        assert!(spool
            .dir(SpoolDir::Synced)
            .join(format!("{}.json", a.event_id))
            .is_file());
        assert_eq!(spool.prune_with(now, Duration::ZERO, false).unwrap(), would);
        assert!(!spool
            .dir(SpoolDir::Synced)
            .join(format!("{}.json", a.event_id))
            .exists());
        assert!(spool
            .dir(SpoolDir::Synced)
            .join(format!("{}.json", b.event_id))
            .is_file());
    }

    #[test]
    fn doctor_names_problems_and_says_healthy_otherwise() {
        let (_d, spool) = spool();
        let findings = doctor(&spool, Some("p"), SystemTime::now());
        assert_eq!(findings[0].code, "healthy", "{findings:?}");
        let findings = doctor(&spool, Some("other"), SystemTime::now());
        assert!(findings
            .iter()
            .any(|f| f.code == "project_mismatch" && f.level == "error"));
        let e = event(0, json!({"body": "a"}));
        spool.publish(&e).unwrap();
        decide(
            &spool,
            &e,
            SpoolDir::Conflicts,
            ReceiptStatus::Conflict,
            "x",
        );
        let findings = doctor(&spool, Some("p"), SystemTime::now());
        assert!(findings.iter().any(|f| f.code == "conflicts"));
    }

    /// The test senders never wait, so one poll finishes an upload.
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match future.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(value) => value,
            std::task::Poll::Pending => panic!("the test sender does not wait"),
        }
    }

    fn server_receipts(batch: &[(String, String)], status: ReceiptStatus) -> Vec<Receipt> {
        batch
            .iter()
            .map(|(id, body)| Receipt::new(id, "p", status, content_hash(body.as_bytes())))
            .collect()
    }

    #[test]
    fn upload_applies_remote_receipts_in_bounded_batches() {
        let dir = tempfile::tempdir().unwrap();
        let limits = Limits {
            max_batch_size: 2,
            ..Limits::default()
        };
        let (spool, _) = Spool::init(dir.path(), Some("p"), limits).unwrap();
        for n in 0..5 {
            spool
                .publish(&event(n, json!({"body": format!("d{n}")})))
                .unwrap();
        }
        let mut sizes = Vec::new();
        let report = block_on(upload(&spool, "client", usize::MAX, |batch| {
            sizes.push(batch.len());
            std::future::ready(Ok(server_receipts(&batch, ReceiptStatus::Accepted)))
        }))
        .unwrap();
        assert_eq!(report.accepted, 5);
        assert_eq!(sizes, vec![2, 2, 1]);
        let s = spool.status(SystemTime::now()).unwrap();
        assert_eq!((s.pending, s.synced), (0, 5));
    }

    /// P04-R04: a remote `unauthorized` receipt files the event in
    /// `conflicts/` for review, as the local import path does, not in
    /// `rejected/`.
    #[test]
    fn a_remote_unauthorized_receipt_waits_in_conflicts() {
        let (_d, spool) = spool();
        let e = event(0, json!({"body": "a"}));
        spool.publish(&e).unwrap();
        let report = block_on(upload(&spool, "client", 10, |batch| {
            std::future::ready(Ok(server_receipts(&batch, ReceiptStatus::Unauthorized)))
        }))
        .unwrap();
        assert_eq!(report.unauthorized, 1);
        assert_eq!((report.conflicts, report.rejected), (0, 0));
        let s = spool.status(SystemTime::now()).unwrap();
        assert_eq!((s.pending, s.rejected), (0, 0));
        assert_eq!((s.conflicts, s.unauthorized), (1, 1));
        assert_eq!(
            spool.receipt(&e.event_id).unwrap().unwrap().status,
            ReceiptStatus::Unauthorized
        );
        // Not picked up again by a later upload.
        let mut sent = 0;
        block_on(upload(&spool, "client", 10, |batch| {
            sent += batch.len();
            std::future::ready(Ok(server_receipts(&batch, ReceiptStatus::Accepted)))
        }))
        .unwrap();
        assert_eq!(sent, 0);
    }

    #[test]
    fn an_interrupted_upload_keeps_everything_and_a_resend_is_safe() {
        let (_d, spool) = spool();
        let e = event(0, json!({"body": "a"}));
        spool.publish(&e).unwrap();
        let report = block_on(upload(&spool, "client", 10, |_| {
            std::future::ready(Err("connection reset".to_string()))
        }))
        .unwrap();
        assert_eq!(report.failed.as_deref(), Some("connection reset"));
        assert_eq!(spool.status(SystemTime::now()).unwrap().pending, 1);
        assert_eq!(
            spool
                .receipt(&e.event_id)
                .unwrap()
                .unwrap()
                .reason
                .as_deref(),
            Some("remote_unreachable")
        );
        // The server had imported it before the answer was lost.
        let report = block_on(upload(&spool, "client", 10, |batch| {
            std::future::ready(Ok(server_receipts(&batch, ReceiptStatus::AlreadyImported)))
        }))
        .unwrap();
        assert_eq!(report.already_imported, 1);
        assert_eq!(spool.status(SystemTime::now()).unwrap().synced, 1);
    }

    #[test]
    fn a_receipt_for_other_bytes_or_no_receipt_keeps_the_event_pending() {
        let (_d, spool) = spool();
        let e = event(0, json!({"body": "a"}));
        spool.publish(&e).unwrap();
        let report = block_on(upload(&spool, "client", 10, |batch| {
            std::future::ready(Ok(vec![Receipt::new(
                &batch[0].0,
                "p",
                ReceiptStatus::Accepted,
                "not-the-hash",
            )]))
        }))
        .unwrap();
        assert_eq!(report.unanswered, 1);
        assert_eq!(spool.status(SystemTime::now()).unwrap().pending, 1);
        // An invalid event is never sent.
        let bad = event(1, json!({}));
        spool.publish(&bad).unwrap();
        let mut sent = Vec::new();
        block_on(upload(&spool, "client", 10, |batch| {
            sent.extend(batch.iter().map(|(id, _)| id.clone()));
            std::future::ready(Ok(server_receipts(&batch, ReceiptStatus::Accepted)))
        }))
        .unwrap();
        assert!(!sent.contains(&bad.event_id));
        assert_eq!(spool.status(SystemTime::now()).unwrap().rejected, 1);
    }
}

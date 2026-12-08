//! Offline reconstruction (Phase E): what an agent knows without ax is the
//! last snapshot plus the events still waiting, in the order ax will apply
//! them. Stale or incomplete context is reported, never hidden.

use std::path::Path;
use std::time::SystemTime;

use crate::model::{Event, Snapshot};
use crate::spool::{Spool, SpoolDir, SpoolError};

/// The snapshot file inside `context/`.
pub const SNAPSHOT_FILE: &str = "latest.json";

#[derive(Debug, Default)]
pub struct Reconstruction {
    /// The last snapshot ax wrote, if it is readable.
    pub snapshot: Option<Snapshot>,
    /// True when there is no snapshot, it has no `valid_until`, or that time
    /// has passed. Rules, plans and authorization in it must then be checked
    /// again before they are relied on.
    pub stale: bool,
    /// Why the snapshot could not be read.
    pub snapshot_error: Option<String>,
    /// Events not yet applied (pending and processing), in apply order.
    pub pending: Vec<Event>,
    /// Pending files that do not parse as an event (yet).
    pub unreadable: Vec<String>,
    /// Events waiting for a person in `conflicts/`.
    pub conflicts: usize,
    /// Events quarantined in `rejected/`.
    pub rejected: usize,
}

fn event_files(dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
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
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.file_type().is_file() {
            out.push((stem.to_string(), entry.path()));
        }
    }
    out
}

fn stale(snapshot: &Snapshot, now: SystemTime) -> bool {
    let Some(until) = snapshot.data.get("valid_until").and_then(|v| v.as_str()) else {
        return true;
    };
    match chrono::DateTime::parse_from_rfc3339(until) {
        Ok(until) => chrono::DateTime::<chrono::Utc>::from(now) >= until,
        Err(_) => true,
    }
}

/// Read the snapshot and the unapplied events of `spool`. Files are read
/// as untrusted input; nothing is changed.
pub fn reconstruct(spool: &Spool, now: SystemTime) -> Result<Reconstruction, SpoolError> {
    let mut out = Reconstruction {
        stale: true,
        ..Reconstruction::default()
    };
    let max = spool.limits().max_event_size_bytes;
    let path = spool.dir(SpoolDir::Context).join(SNAPSHOT_FILE);
    match std::fs::read(&path) {
        Ok(bytes) if bytes.len() as u64 <= max.saturating_mul(16) => {
            match serde_json::from_slice::<Snapshot>(&bytes) {
                Ok(snapshot) => {
                    out.stale = stale(&snapshot, now);
                    out.snapshot = Some(snapshot);
                }
                Err(e) => out.snapshot_error = Some(format!("unreadable snapshot: {e}")),
            }
        }
        Ok(_) => out.snapshot_error = Some("snapshot is too large".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            out.snapshot_error = Some("no snapshot yet".into());
        }
        Err(e) => out.snapshot_error = Some(e.to_string()),
    }
    for dir in [SpoolDir::Pending, SpoolDir::Processing] {
        for (id, path) in event_files(&spool.dir(dir)) {
            let event = std::fs::read(&path)
                .ok()
                .filter(|b| b.len() as u64 <= max)
                .and_then(|b| serde_json::from_slice::<Event>(&b).ok());
            match event {
                Some(event) => out.pending.push(event),
                None => out.unreadable.push(id),
            }
        }
    }
    out.pending.sort_by(|a, b| {
        (a.stream_id.as_str(), a.sequence, a.event_id.as_str()).cmp(&(
            b.stream_id.as_str(),
            b.sequence,
            b.event_id.as_str(),
        ))
    });
    out.conflicts = event_files(&spool.dir(SpoolDir::Conflicts)).len();
    out.rejected = event_files(&spool.dir(SpoolDir::Rejected)).len();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EventType;
    use crate::Limits;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn snapshot_plus_pending_events_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let (spool, _) = Spool::init(dir.path(), Some("p"), Limits::default()).unwrap();
        let now = SystemTime::now();
        let until =
            chrono::DateTime::<chrono::Utc>::from(now + Duration::from_secs(3600)).to_rfc3339();
        let snapshot = Snapshot::new("context", "p", "local", json!({ "valid_until": until }));
        spool
            .write_atomic(
                &spool.dir(SpoolDir::Context).join(SNAPSHOT_FILE),
                &serde_json::to_vec(&snapshot).unwrap(),
            )
            .unwrap();
        for n in [2u64, 0, 1] {
            let e = Event::new(
                EventType::DecisionRecorded,
                "p",
                "offline:s",
                n,
                "a",
                json!({"body": "x"}),
            );
            spool.publish(&e).unwrap();
        }
        std::fs::write(
            spool.dir(SpoolDir::Pending).join("half-written.json"),
            b"{\"protocol\":",
        )
        .unwrap();
        let r = reconstruct(&spool, now).unwrap();
        assert!(!r.stale);
        assert_eq!(r.snapshot.unwrap().snapshot_id, snapshot.snapshot_id);
        assert_eq!(
            r.pending.iter().map(|e| e.sequence).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(r.unreadable, vec!["half-written".to_string()]);
        // A day later the same snapshot is stale.
        let later = reconstruct(&spool, now + Duration::from_secs(7200)).unwrap();
        assert!(later.stale);
    }

    #[test]
    fn no_snapshot_is_reported_as_stale_not_as_empty_context() {
        let dir = tempfile::tempdir().unwrap();
        let (spool, _) = Spool::init(dir.path(), Some("p"), Limits::default()).unwrap();
        let r = reconstruct(&spool, SystemTime::now()).unwrap();
        assert!(r.snapshot.is_none());
        assert!(r.stale);
        assert_eq!(r.snapshot_error.as_deref(), Some("no snapshot yet"));
    }
}

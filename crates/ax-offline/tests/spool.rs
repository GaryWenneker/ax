//! Phase B acceptance tests: the spool works with no MCP server, no ax
//! command and no database, only files. Test ids refer to
//! docs/specs/resilient-memory/REQUEST.md section 14.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, SystemTime};

use ax_offline::{
    validate_event, Event, EventType, Limits, PublishOutcome, Receipt, ReceiptStatus,
    RejectionCode, Spool, SpoolDir, SpoolError,
};
use serde_json::json;

const PROJECT: &str = "proj-1";

fn init(dir: &Path) -> Spool {
    Spool::init(dir, Some(PROJECT), Limits::default())
        .unwrap()
        .0
}

fn with_limits(dir: &Path, limits: Limits) -> Spool {
    Spool::init(dir, Some(PROJECT), limits).unwrap().0
}

fn decision(sequence: u64) -> Event {
    Event::new(
        EventType::DecisionRecorded,
        PROJECT,
        "offline:test-stream",
        sequence,
        "test-agent",
        json!({"title": "t", "body": format!("decision {sequence}")}),
    )
}

fn later(secs: u64) -> SystemTime {
    SystemTime::now() + Duration::from_secs(secs)
}

fn ids(spool: &Spool) -> Vec<String> {
    spool
        .discover(SystemTime::now())
        .unwrap()
        .into_iter()
        .map(|d| d.event_id)
        .collect()
}

// B.1: initialization creates what is missing and keeps what exists.
#[test]
fn init_creates_the_layout_and_keeps_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let (spool, report) = Spool::init(dir.path(), Some(PROJECT), Limits::default()).unwrap();
    for d in SpoolDir::ALL {
        assert!(spool.dir(d).is_dir(), "{} missing", d.name());
    }
    assert!(report.created.contains(&"manifest.json".to_string()));
    assert!(spool.root().join("protocol.md").is_file());
    assert!(spool.root().join("schemas/event-v1.schema.json").is_file());

    // A hand-edited protocol guide survives a second init.
    fs::write(spool.root().join("protocol.md"), "team notes").unwrap();
    let (_, again) = Spool::init(dir.path(), Some(PROJECT), Limits::default()).unwrap();
    assert!(again.created.is_empty(), "{:?}", again.created);
    assert!(again.refreshed.is_empty(), "{:?}", again.refreshed);
    assert_eq!(again.modified, vec!["protocol.md".to_string()]);
    assert_eq!(
        fs::read_to_string(spool.root().join("protocol.md")).unwrap(),
        "team notes"
    );
    // Every schema shipped is valid JSON.
    for name in ["event", "receipt", "snapshot"] {
        let path = spool.root().join(format!("schemas/{name}-v1.schema.json"));
        serde_json::from_slice::<serde_json::Value>(&fs::read(path).unwrap()).unwrap();
    }
}

/// The sentence version 5 of the guide added; without it, the body is
/// version 4 exactly as earlier ax versions wrote it (unstamped).
const V5_SENTENCE: &str = " A time more\nthan 30 days before ax imports the event is kept as 30 days before the\nimport, so an event cannot date itself back further.";

/// The guide body (without its stamp line) and the stamp line.
fn guide(spool: &Spool) -> (String, String) {
    let text = fs::read_to_string(spool.root().join("protocol.md")).unwrap();
    let (stamp, body) = text.split_once('\n').unwrap();
    (body.to_string(), stamp.to_string())
}

fn stamp(version: u32, body: &str) -> String {
    format!(
        "<!-- ax-offline-protocol v{version} blake3:{} -->\n{body}",
        ax_offline::validate::content_hash(body.as_bytes())
    )
}

// P04-R05-F05: the guide is versioned. An unmodified older copy (stamped,
// or a known unstamped version) is refreshed; an edited copy and one a
// newer ax wrote are kept and reported.
#[test]
fn init_refreshes_an_unmodified_older_protocol_guide() {
    use ax_offline::spool::{ProtocolGuide, PROTOCOL_VERSION};
    let dir = tempfile::tempdir().unwrap();
    let (spool, report) = Spool::init(dir.path(), Some(PROJECT), Limits::default()).unwrap();
    assert!(report.created.contains(&"protocol.md".to_string()));
    let (current_body, current_stamp) = guide(&spool);
    assert_eq!(
        current_stamp,
        stamp(PROTOCOL_VERSION, &current_body)
            .lines()
            .next()
            .unwrap()
    );
    assert!(
        current_body.contains(V5_SENTENCE),
        "the template changed: update V5_SENTENCE"
    );
    assert_eq!(spool.refresh_protocol().unwrap(), ProtocolGuide::Current);
    let path = spool.root().join("protocol.md");
    let current = fs::read_to_string(&path).unwrap();

    // Version 4 as ax wrote it, without a stamp, with LF or CRLF line ends.
    let v4 = current_body.replace(V5_SENTENCE, "");
    for legacy in [v4.clone(), v4.replace('\n', "\r\n")] {
        fs::write(&path, &legacy).unwrap();
        let (_, again) = Spool::init(dir.path(), Some(PROJECT), Limits::default()).unwrap();
        assert_eq!(again.refreshed, vec!["protocol.md".to_string()]);
        assert!(again.modified.is_empty(), "{:?}", again.modified);
        assert_eq!(fs::read_to_string(&path).unwrap(), current);
    }

    // An older stamped version, unmodified: refreshed.
    fs::write(&path, stamp(PROTOCOL_VERSION - 1, &v4)).unwrap();
    assert_eq!(spool.refresh_protocol().unwrap(), ProtocolGuide::Refreshed);
    assert_eq!(fs::read_to_string(&path).unwrap(), current);

    // A stamped copy a person edited: kept and reported.
    let edited = stamp(PROTOCOL_VERSION - 1, &v4).replace("## 5. Rules", "## 5. Our rules");
    fs::write(&path, &edited).unwrap();
    let (_, again) = Spool::init(dir.path(), Some(PROJECT), Limits::default()).unwrap();
    assert_eq!(again.modified, vec!["protocol.md".to_string()]);
    assert!(again.kept.contains(&"protocol.md".to_string()));
    assert!(again.refreshed.is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);

    // An edited unstamped copy is a person's too.
    let notes = format!("{v4}\nOur team note.\n");
    fs::write(&path, &notes).unwrap();
    assert_eq!(spool.refresh_protocol().unwrap(), ProtocolGuide::Modified);
    assert_eq!(fs::read_to_string(&path).unwrap(), notes);

    // A newer ax wrote it: kept as it is.
    let newer = stamp(PROTOCOL_VERSION + 1, "# A later guide\n");
    fs::write(&path, &newer).unwrap();
    assert_eq!(spool.refresh_protocol().unwrap(), ProtocolGuide::Newer);
    assert_eq!(fs::read_to_string(&path).unwrap(), newer);

    // Missing: written again.
    fs::remove_file(&path).unwrap();
    assert_eq!(spool.refresh_protocol().unwrap(), ProtocolGuide::Created);
    assert_eq!(fs::read_to_string(&path).unwrap(), current);
}

#[test]
fn init_fills_a_missing_project_id_but_never_replaces_one() {
    let dir = tempfile::tempdir().unwrap();
    let (spool, _) = Spool::init(dir.path(), None, Limits::default()).unwrap();
    assert_eq!(spool.manifest().unwrap().unwrap().project_id, None);
    Spool::init(dir.path(), Some(PROJECT), Limits::default()).unwrap();
    assert_eq!(
        spool.manifest().unwrap().unwrap().project_id.as_deref(),
        Some(PROJECT)
    );
    let err = Spool::init(dir.path(), Some("someone-else"), Limits::default()).unwrap_err();
    assert!(matches!(err, SpoolError::ProjectMismatch));
}

#[cfg(unix)]
#[test]
fn spool_folders_and_files_are_private_to_the_owner() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&spool.dir(SpoolDir::Pending)), 0o700);
    let event = decision(0);
    spool.publish(&event).unwrap();
    let path = spool
        .dir(SpoolDir::Pending)
        .join(format!("{}.json", event.event_id));
    assert_eq!(mode(&path), 0o600);
}

// B.5, TEST-018, TEST-030: atomic publication, safe retry, no overwrite.
#[test]
fn publish_is_atomic_idempotent_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    let event = decision(0);
    assert_eq!(spool.publish(&event).unwrap(), PublishOutcome::Published);
    assert_eq!(
        spool.publish(&event).unwrap(),
        PublishOutcome::AlreadyPublished
    );

    let mut changed = event.clone();
    changed.payload = json!({"body": "different"});
    let err = spool.publish(&changed).unwrap_err();
    assert!(matches!(err, SpoolError::Collision { .. }));
    let stored = fs::read(
        spool
            .dir(SpoolDir::Pending)
            .join(format!("{}.json", event.event_id)),
    )
    .unwrap();
    assert_eq!(stored, serde_json::to_vec_pretty(&event).unwrap());
    // Staging is empty after publishing.
    assert_eq!(
        fs::read_dir(spool.dir(SpoolDir::Staging)).unwrap().count(),
        0
    );
    assert_eq!(ids(&spool), vec![event.event_id]);
}

// B.8 / AC-B.8.3, TEST-004, TEST-005, TEST-006: an agent that can only create
// files publishes an event ax accepts, with no ax process involved.
#[test]
fn a_file_only_agent_publishes_with_a_ready_marker() {
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    let pending = spool.dir(SpoolDir::Pending);
    let id = "5b0f2a8e-1c3d-4e5f-8a9b-0c1d2e3f4a5b";
    let event = format!(
        r#"{{
  "protocol": "ax.offline", "schema_version": 1, "event_id": "{id}",
  "event_type": "plan.step.completed", "publication": "marker",
  "project_id": "{PROJECT}", "session_id": "offline:chat-1", "stream_id": "offline:cursor-1",
  "sequence": 0, "source": {{"agent": "cursor", "reason": "mcp_and_cli_unavailable"}},
  "references": {{"spec_id": "AX-SPEC-RESILIENT-MEMORY", "plan_id": "AX-PLAN-RESILIENT-MEMORY-B", "step_id": "B.5"}},
  "payload": {{"note": "publication works", "evidence": ["cargo test -p ax-offline"]}}
}}"#
    );
    fs::write(pending.join(format!("{id}.json")), &event).unwrap();
    // TEST-023: without its marker the event is not consumed.
    assert!(ids(&spool).is_empty());
    assert_eq!(
        spool.status(SystemTime::now()).unwrap().pending_incomplete,
        1
    );

    // TEST-024: a half-written marker is not a marker.
    fs::write(
        pending.join(format!("{id}.ready.json")),
        r#"{"protocol": "ax.off"#,
    )
    .unwrap();
    assert!(ids(&spool).is_empty());

    fs::write(
        pending.join(format!("{id}.ready.json")),
        format!(r#"{{"protocol": "ax.offline.ready", "schema_version": 1, "event_id": "{id}"}}"#),
    )
    .unwrap();
    assert_eq!(ids(&spool), vec![id.to_string()]);

    let claimed = spool.claim(id, "w1").unwrap().unwrap();
    let valid = validate_event(&claimed.bytes, id, Some(PROJECT), spool.limits()).unwrap();
    assert_eq!(valid.event_type, EventType::PlanStepCompleted);
    assert_eq!(
        valid.event.references.unwrap().step_id.as_deref(),
        Some("B.5")
    );
}

// TEST-021, TEST-022: an incomplete event waits for the grace period, then is
// handed to the worker, which rejects it as malformed. Nothing is lost.
#[test]
fn incomplete_json_waits_then_is_quarantined() {
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    let pending = spool.dir(SpoolDir::Pending);
    fs::write(
        pending.join("half.json"),
        r#"{"protocol": "ax.offline", "event_"#,
    )
    .unwrap();
    assert!(ids(&spool).is_empty());
    let after_grace = spool.discover(later(120)).unwrap();
    assert_eq!(after_grace.len(), 1);

    let claimed = spool.claim("half", "w1").unwrap().unwrap();
    let rejection =
        validate_event(&claimed.bytes, "half", Some(PROJECT), spool.limits()).unwrap_err();
    assert_eq!(rejection.code, RejectionCode::MalformedJson);
    let receipt = Receipt::new("half", PROJECT, rejection.code.receipt_status(), "h");
    spool
        .complete(
            claimed,
            &receipt,
            SpoolDir::Rejected,
            Some((rejection.code, rejection.detail.as_str())),
        )
        .unwrap();
    let rejected = spool.dir(SpoolDir::Rejected);
    assert!(rejected.join("half.json").is_file());
    let reason = fs::read_to_string(rejected.join("half.reason.json")).unwrap();
    assert!(reason.contains("malformed_json"));
    assert_eq!(
        spool.receipt("half").unwrap().unwrap().status,
        ReceiptStatus::Rejected
    );
}

// D.4 groundwork, TEST-028: concurrent workers claim each event exactly once.
#[test]
fn concurrent_workers_claim_each_event_once() {
    let dir = tempfile::tempdir().unwrap();
    let spool = with_limits(
        dir.path(),
        Limits {
            max_batch_size: 1000,
            ..Limits::default()
        },
    );
    let mut published = HashSet::new();
    for seq in 0..200 {
        let e = decision(seq);
        spool.publish(&e).unwrap();
        published.insert(e.event_id);
    }
    let workers = 8;
    let barrier = Arc::new(Barrier::new(workers));
    let handles: Vec<_> = (0..workers)
        .map(|w| {
            let spool = spool.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                let mut mine = Vec::new();
                for d in spool.discover(SystemTime::now()).unwrap() {
                    if let Some(c) = spool.claim(&d.event_id, &format!("w{w}")).unwrap() {
                        mine.push(c.event_id);
                    }
                }
                mine
            })
        })
        .collect();
    let mut claimed = Vec::new();
    for h in handles {
        claimed.extend(h.join().unwrap());
    }
    let unique: HashSet<_> = claimed.iter().cloned().collect();
    assert_eq!(claimed.len(), unique.len(), "an event was claimed twice");
    assert_eq!(unique, published, "an event was not claimed");
}

// AC-B.8.4, TEST-027, TEST-062: ten agents publish at once without loss or
// corruption.
#[test]
fn ten_agents_publish_concurrently() {
    let dir = tempfile::tempdir().unwrap();
    let spool = with_limits(
        dir.path(),
        Limits {
            max_batch_size: 10_000,
            ..Limits::default()
        },
    );
    let barrier = Arc::new(Barrier::new(10));
    let handles: Vec<_> = (0..10)
        .map(|agent| {
            let spool = spool.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                (0..50)
                    .map(|seq| {
                        let mut e = decision(seq);
                        e.stream_id = format!("offline:agent-{agent}");
                        spool.publish(&e).unwrap();
                        e
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let events: Vec<Event> = handles
        .into_iter()
        .flat_map(|h| h.join().unwrap())
        .collect();
    assert_eq!(events.len(), 500);
    let found: HashSet<String> = ids(&spool).into_iter().collect();
    assert_eq!(found.len(), 500);
    for e in events {
        let path = spool
            .dir(SpoolDir::Pending)
            .join(format!("{}.json", e.event_id));
        let bytes = fs::read(path).unwrap();
        validate_event(&bytes, &e.event_id, Some(PROJECT), spool.limits()).unwrap();
    }
}

// TEST-029: a claim left by a crashed worker returns to pending.
#[test]
fn a_stale_claim_returns_to_pending() {
    let dir = tempfile::tempdir().unwrap();
    let spool = with_limits(
        dir.path(),
        Limits {
            claim_timeout: Duration::from_secs(60),
            ..Limits::default()
        },
    );
    let e = decision(0);
    spool.publish(&e).unwrap();
    let claimed = spool.claim(&e.event_id, "crashed").unwrap().unwrap();
    assert!(ids(&spool).is_empty());
    assert_eq!(spool.release_stale_claims(SystemTime::now()).unwrap(), 0);
    assert_eq!(spool.release_stale_claims(later(120)).unwrap(), 1);
    assert_eq!(ids(&spool), vec![e.event_id.clone()]);

    // The crashed worker wakes up: its completion must not move the event
    // that is pending again.
    let receipt = Receipt::new(&e.event_id, PROJECT, ReceiptStatus::Accepted, "h");
    spool
        .complete(claimed, &receipt, SpoolDir::Synced, None)
        .unwrap();
    assert_eq!(ids(&spool), vec![e.event_id.clone()]);
    assert!(spool.receipt(&e.event_id).unwrap().is_none());

    // A fresh worker finishes it.
    let again = spool.claim(&e.event_id, "w2").unwrap().unwrap();
    spool
        .complete(again, &receipt, SpoolDir::Synced, None)
        .unwrap();
    assert!(spool
        .dir(SpoolDir::Synced)
        .join(format!("{}.json", e.event_id))
        .is_file());
    assert_eq!(
        fs::read_dir(spool.dir(SpoolDir::Processing))
            .unwrap()
            .count(),
        0
    );
}

// B.6 deferred: a deferred event goes back to pending and counts attempts.
#[test]
fn deferring_keeps_the_event_and_counts_attempts() {
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    let e = decision(0);
    spool.publish(&e).unwrap();
    for attempt in 1..=3 {
        let c = spool.claim(&e.event_id, "w").unwrap().unwrap();
        let r = Receipt::new(&e.event_id, PROJECT, ReceiptStatus::Deferred, "h");
        spool.defer(c, &r).unwrap();
        assert_eq!(
            spool.receipt(&e.event_id).unwrap().unwrap().attempts,
            attempt
        );
        assert_eq!(ids(&spool), vec![e.event_id.clone()]);
    }
}

// TEST-074, TEST-075: prune removes only acknowledged synced events past
// retention.
#[test]
fn prune_never_removes_unacknowledged_events() {
    let dir = tempfile::tempdir().unwrap();
    let spool = with_limits(
        dir.path(),
        Limits {
            retention: Duration::from_secs(60),
            ..Limits::default()
        },
    );
    let accepted = decision(0);
    let conflicted = decision(1);
    let waiting = decision(2);
    for e in [&accepted, &conflicted, &waiting] {
        spool.publish(e).unwrap();
    }
    let c = spool.claim(&accepted.event_id, "w").unwrap().unwrap();
    spool
        .complete(
            c,
            &Receipt::new(&accepted.event_id, PROJECT, ReceiptStatus::Accepted, "h"),
            SpoolDir::Synced,
            None,
        )
        .unwrap();
    let c = spool.claim(&conflicted.event_id, "w").unwrap().unwrap();
    spool
        .complete(
            c,
            &Receipt::new(&conflicted.event_id, PROJECT, ReceiptStatus::Conflict, "h"),
            SpoolDir::Conflicts,
            None,
        )
        .unwrap();

    assert_eq!(
        spool.prune(SystemTime::now()).unwrap(),
        0,
        "retention not reached"
    );
    // A synced file whose receipt does not permit cleanup is kept.
    fs::copy(
        spool
            .dir(SpoolDir::Conflicts)
            .join(format!("{}.json", conflicted.event_id)),
        spool
            .dir(SpoolDir::Synced)
            .join(format!("{}.json", conflicted.event_id)),
    )
    .unwrap();
    assert_eq!(spool.prune(later(3600)).unwrap(), 1);
    let synced = spool.dir(SpoolDir::Synced);
    assert!(!synced.join(format!("{}.json", accepted.event_id)).exists());
    assert!(synced
        .join(format!("{}.json", conflicted.event_id))
        .exists());
    assert!(spool
        .dir(SpoolDir::Conflicts)
        .join(format!("{}.json", conflicted.event_id))
        .exists());
    assert_eq!(ids(&spool), vec![waiting.event_id.clone()]);
}

// P04-R05-F09: `committed` counts applied events by their receipts, so a
// prune of `synced/` does not make committed events disappear from it.
#[test]
fn committed_stays_counted_after_a_prune() {
    let dir = tempfile::tempdir().unwrap();
    let spool = with_limits(
        dir.path(),
        Limits {
            retention: Duration::from_secs(60),
            ..Limits::default()
        },
    );
    let accepted = decision(0);
    let conflicted = decision(1);
    let deferred = decision(2);
    for e in [&accepted, &conflicted, &deferred] {
        spool.publish(e).unwrap();
    }
    for (event, status, folder) in [
        (&accepted, ReceiptStatus::Accepted, SpoolDir::Synced),
        (
            &conflicted,
            ReceiptStatus::Unauthorized,
            SpoolDir::Conflicts,
        ),
    ] {
        let c = spool.claim(&event.event_id, "w").unwrap().unwrap();
        spool
            .complete(
                c,
                &Receipt::new(&event.event_id, PROJECT, status, "h"),
                folder,
                None,
            )
            .unwrap();
    }
    let c = spool.claim(&deferred.event_id, "w").unwrap().unwrap();
    spool
        .defer(
            c,
            &Receipt::new(&deferred.event_id, PROJECT, ReceiptStatus::Deferred, "h"),
        )
        .unwrap();
    let before = spool.status(SystemTime::now()).unwrap();
    assert_eq!(
        (
            before.committed,
            before.synced,
            before.unauthorized,
            before.pending
        ),
        (1, 1, 1, 1),
        "{before:?}"
    );
    assert_eq!(spool.prune(later(3600)).unwrap(), 1);
    let after = spool.status(SystemTime::now()).unwrap();
    assert_eq!(after.synced, 0, "{after:?}");
    assert_eq!(after.committed, 1, "{after:?}");
    assert_eq!((after.unauthorized, after.pending), (1, 1), "{after:?}");
}

// TEST-026, B.7: a full spool refuses new events and deletes nothing.
#[test]
fn storage_pressure_refuses_without_deleting() {
    let dir = tempfile::tempdir().unwrap();
    let spool = with_limits(
        dir.path(),
        Limits {
            max_storage_bytes: 2_000,
            ..Limits::default()
        },
    );
    let mut published = 0;
    let err = loop {
        match spool.publish(&decision(published)) {
            Ok(_) => published += 1,
            Err(e) => break e,
        }
        assert!(published < 100, "limit never reached");
    };
    assert!(matches!(err, SpoolError::StoragePressure { .. }));
    assert_eq!(ids(&spool).len() as u64, published);
}

// TEST-054: an oversized event is refused on publish and rejected on import.
#[test]
fn oversized_events_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let spool = with_limits(
        dir.path(),
        Limits {
            max_event_size_bytes: 512,
            ..Limits::default()
        },
    );
    let mut e = decision(0);
    e.payload = json!({"body": "x".repeat(1024)});
    assert!(matches!(
        spool.publish(&e).unwrap_err(),
        SpoolError::TooLarge { .. }
    ));

    // Written by hand, it is still discovered so the worker can reject it.
    let pending = spool.dir(SpoolDir::Pending);
    fs::write(pending.join("big.json"), vec![b' '; 2048]).unwrap();
    let c = spool.claim("big", "w").unwrap().unwrap();
    let r = validate_event(&c.bytes, "big", Some(PROJECT), spool.limits()).unwrap_err();
    assert_eq!(r.code, RejectionCode::TooLarge);
}

// TEST-050: ids that would leave the spool never reach the filesystem.
#[test]
fn traversal_ids_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    for bad in ["../escape", "a/b", "..", "CON"] {
        assert!(matches!(
            spool.publish_bytes(bad, b"{}").unwrap_err(),
            SpoolError::InvalidEventId
        ));
        assert!(matches!(
            spool.claim(bad, "w").unwrap_err(),
            SpoolError::InvalidEventId
        ));
    }
    assert!(!dir.path().join(".ax/escape.json").exists());
}

// TEST-051: symbolic links are never followed.
#[cfg(unix)]
#[test]
fn symlinks_are_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    let outside = dir.path().join("outside.json");
    fs::write(&outside, serde_json::to_vec(&decision(0)).unwrap()).unwrap();
    let link = spool.dir(SpoolDir::Pending).join("linked.json");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    assert!(ids(&spool).is_empty());
    assert!(matches!(
        spool.claim("linked", "w").unwrap_err(),
        SpoolError::UnsafePath(_)
    ));
    assert_eq!(spool.status(SystemTime::now()).unwrap().ignored, 1);

    // A symlinked spool folder is refused as a whole.
    let other = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    fs::create_dir(project.path().join(".ax")).unwrap();
    std::os::unix::fs::symlink(other.path(), project.path().join(".ax/offline")).unwrap();
    assert!(matches!(
        Spool::init(project.path(), Some(PROJECT), Limits::default()).unwrap_err(),
        SpoolError::UnsafePath(_)
    ));
}

// TEST-010: a read-only spool cannot persist; the caller sees an error and
// reports UNPERSISTED rather than losing the event silently.
#[cfg(unix)]
#[test]
fn a_read_only_spool_reports_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    for d in [SpoolDir::Pending, SpoolDir::Staging] {
        fs::set_permissions(spool.dir(d), fs::Permissions::from_mode(0o500)).unwrap();
    }
    let result = spool.publish(&decision(0));
    for d in [SpoolDir::Pending, SpoolDir::Staging] {
        fs::set_permissions(spool.dir(d), fs::Permissions::from_mode(0o700)).unwrap();
    }
    // Root bypasses permission bits; the check only means something otherwise.
    if unsafe_is_root() {
        return;
    }
    assert!(matches!(result.unwrap_err(), SpoolError::Io { .. }));
}

#[cfg(unix)]
fn unsafe_is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    // `USER` is not set in every environment (containers run as root
    // without it); on Linux `/proc/self` is owned by the effective user.
    std::env::var("USER").map(|u| u == "root").unwrap_or(false)
        || fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

// TEST-055: a project whose policy switches offline persistence off refuses.
#[test]
fn a_disabled_manifest_refuses_publication() {
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    let path = spool.root().join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["enabled"] = json!(false);
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    assert!(matches!(
        spool.publish(&decision(0)).unwrap_err(),
        SpoolError::Disabled
    ));
}

// TEST-057 groundwork: the empty-queue check is a single directory peek.
#[test]
fn an_empty_spool_has_nothing_pending() {
    let dir = tempfile::tempdir().unwrap();
    let spool = init(dir.path());
    assert!(!spool.has_pending());
    spool.publish(&decision(0)).unwrap();
    assert!(spool.has_pending());
    let status = spool.status(SystemTime::now()).unwrap();
    assert_eq!(status.pending, 1);
    assert_eq!(status.project_id.as_deref(), Some(PROJECT));
    assert!(status.storage_bytes > 0);
}

#[test]
fn uploaded_marker_bytes_are_complete_without_the_agents_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let spool = init(tmp.path());
    // A file-only agent's event, as a remote upload carries it: its exact
    // bytes, publication "marker", but not its ready file.
    let mut e = decision(0);
    e.publication = ax_offline::Publication::Marker;
    let bytes = serde_json::to_vec_pretty(&e).unwrap();
    spool.publish_bytes(&e.event_id, &bytes).unwrap();
    let found = spool.discover(SystemTime::now()).unwrap();
    assert_eq!(found.len(), 1, "the event must not wait for a marker");
    let pending = spool.dir(ax_offline::SpoolDir::Pending);
    assert_eq!(
        fs::read(pending.join(format!("{}.json", e.event_id))).unwrap(),
        bytes
    );
    // A resend is a no-op and keeps everything as it is.
    assert!(spool.publish_bytes(&e.event_id, &bytes).is_ok());
    assert_eq!(spool.discover(SystemTime::now()).unwrap().len(), 1);
}

// P04.F: credentials are refused at capture, not only quarantined at import.
#[test]
fn publish_refuses_an_event_with_a_credential_and_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let spool = init(tmp.path());
    let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let mut e = decision(0);
    e.payload = json!({"body": format!("deploy with {secret}")});
    let err = spool.publish(&e).unwrap_err();
    assert!(err.is_credential_refusal(), "{err}");
    assert!(err.to_string().contains("$.payload.body"), "{err}");
    assert!(!err.to_string().contains(secret));
    assert!(!spool.has_pending());
    assert!(!spool
        .dir(SpoolDir::Pending)
        .join(format!("{}.json", e.event_id))
        .exists());

    // A credential named by its key is refused as well.
    let mut keyed = decision(1);
    keyed.payload = json!({"body": "b", "api_key": "x"});
    assert!(spool.publish(&keyed).unwrap_err().is_credential_refusal());

    // Other refusals are not mistaken for one, and clean events still go in.
    assert!(!SpoolError::Disabled.is_credential_refusal());
    spool.publish(&decision(2)).unwrap();
    assert_eq!(spool.status(SystemTime::now()).unwrap().pending, 1);
}

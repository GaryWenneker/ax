//! P04.H scenarios for interface resolution and fallback (spec
//! AX-SPEC-INTELLIGENCE-001, plan P04 round R04): the resolver
//! ([`ax_offline::resolve`]) chained into the writer
//! ([`ax_offline::Writer::persist_via`]) with fake transport attempts.
//!
//! No network, no processes: every transport answer is a closure, and the
//! spool lives in a temporary directory. Import, restart and duplicate
//! scenarios that need a database live in `ax-usage/tests/`; CLI exit codes
//! in `ax-cli/tests/error_exit_codes.rs`.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ax_capability::ErrorCode;
use ax_offline::config::{load_transports_from, TransportConfig};
use ax_offline::{
    after_reconcile, resolve, AfterReconcile, Availability, Event, EventType, Exclusion, Failure,
    Identity, Limits, Mode, Outcome, Permissions, Resolution, Spool, SpoolDir, StaticProbe,
    Transport, Writer,
};
use serde_json::json;

const HOST: &str = "https://ax.example.test";

/// Everything reachable: MCP connected, an `ax` executable, a remote host
/// with a token, a writable spool.
fn everything() -> StaticProbe {
    StaticProbe {
        mcp_connected: true,
        cli_executable: Some(PathBuf::from("/opt/ax/bin/ax")),
        rest_host: Some(HOST.into()),
        rest_token_present: true,
        spool_writable: true,
    }
}

/// A spool for project `proj` and a writer on it.
fn writer(dir: &Path) -> Writer {
    Spool::init(dir, Some("proj"), Limits::default()).unwrap();
    let mut identity = Identity::new("claude");
    identity.session_id = Some("axs_3f59fbb525654661".into());
    identity.turn_id = Some("turn-1".into());
    Writer::open(dir, identity, Limits::default()).unwrap()
}

fn decision(w: &mut Writer) -> Event {
    w.prepare(
        EventType::DecisionRecorded,
        json!({"body": "Keep the operation id on every transport."}),
        vec![],
    )
}

/// The machine configuration `machine` (a `"transports"` object), no
/// project file.
fn machine_config(dir: &Path, machine: &str) -> TransportConfig {
    let path = dir.join("machine.json");
    std::fs::write(&path, format!(r#"{{"transports":{machine}}}"#)).unwrap();
    let loaded = load_transports_from(None, Some(&path));
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    loaded.config
}

/// Persist `event` over the resolution's transports with the configured
/// permissions. `answer` plays MCP, the CLI and REST; every transport it is
/// asked for is recorded.
fn persist(
    w: &Writer,
    event: &Event,
    resolution: &Resolution,
    config: &TransportConfig,
    mut answer: impl FnMut(Transport) -> Result<(), Failure>,
) -> (Outcome, Vec<Transport>) {
    let mut calls = Vec::new();
    let outcome = w.persist_via(
        event,
        &resolution.transports,
        config.permissions,
        &mut Availability::default(),
        |t, e| {
            assert_eq!(e.event_id, event.event_id, "the operation id changed");
            calls.push(t);
            answer(t)
        },
    );
    (outcome, calls)
}

fn pending_file(w: &Writer, event: &Event) -> PathBuf {
    w.spool()
        .dir(SpoolDir::Pending)
        .join(format!("{}.json", event.event_id))
}

fn stored(w: &Writer, event: &Event) -> Event {
    serde_json::from_slice(&std::fs::read(pending_file(w, event)).unwrap()).unwrap()
}

// ---------------------------------------------------------------------------
// 1. MCP prohibited by configuration
// ---------------------------------------------------------------------------

#[test]
fn mcp_prohibited_by_config_is_never_tried_and_the_write_goes_over_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let config = machine_config(dir.path(), r#"{"mcp": false}"#);
    let r = resolve("ax_remember", true, &config, &everything()).unwrap();
    assert_eq!(r.exclusion(Transport::Mcp), Some(Exclusion::Forbidden));
    assert_eq!(
        r.transports,
        vec![Transport::Cli, Transport::Rest, Transport::Spool]
    );
    assert_eq!(r.cli_executable, Some(PathBuf::from("/opt/ax/bin/ax")));

    let mut w = writer(dir.path());
    let event = decision(&mut w);
    let (outcome, calls) = persist(&w, &event, &r, &config, |t| match t {
        Transport::Mcp => panic!("MCP is forbidden and was tried"),
        Transport::Cli => Ok(()),
        other => panic!("{other:?} tried after the CLI acknowledged"),
    });
    assert_eq!(calls, vec![Transport::Cli]);
    assert_eq!(outcome.acknowledged_by, Some(Transport::Cli));
    assert_eq!(outcome.mode, Mode::Degraded);
    assert!(!pending_file(&w, &event).exists());

    // Even an order that lists MCP (a hand-built one) cannot reach it: the
    // configured permissions are applied by the chain as well.
    let mut calls = Vec::new();
    let outcome = w.persist_via(
        &event,
        &Transport::PRIORITY,
        config.permissions,
        &mut Availability::default(),
        |t, _| {
            calls.push(t);
            match t {
                Transport::Mcp => panic!("MCP is forbidden and was tried"),
                _ => Ok(()),
            }
        },
    );
    assert_eq!(calls, vec![Transport::Cli]);
    assert_eq!(outcome.acknowledged_by, Some(Transport::Cli));
}

// ---------------------------------------------------------------------------
// 2. CLI unavailable
// ---------------------------------------------------------------------------

#[test]
fn without_the_cli_a_write_falls_back_to_rest_when_a_host_is_configured() {
    let dir = tempfile::tempdir().unwrap();
    let config = TransportConfig::default();
    let probe = StaticProbe {
        cli_executable: None,
        ..everything()
    };
    let r = resolve("ax_intelligence", true, &config, &probe).unwrap();
    assert!(matches!(
        r.exclusion(Transport::Cli),
        Some(Exclusion::Unavailable(_))
    ));
    assert_eq!(r.transports, vec![Transport::Mcp, Transport::Rest]);

    let mut w = writer(dir.path());
    let event = decision(&mut w);
    let (outcome, calls) = persist(&w, &event, &r, &config, |t| match t {
        Transport::Mcp => Err(Failure::from_error_code(ErrorCode::Unavailable, "down")),
        Transport::Rest => Ok(()),
        other => panic!("{other:?} was not resolved and was tried"),
    });
    assert_eq!(calls, vec![Transport::Mcp, Transport::Rest]);
    assert_eq!(outcome.acknowledged_by, Some(Transport::Rest));
    assert_eq!(
        Transport::Rest.acknowledgement_line(),
        "Memory persistence: acknowledged via REST."
    );

    // A CLI that was resolved but fails to start at run time falls through
    // the same way.
    let r = resolve("ax_intelligence", true, &config, &everything()).unwrap();
    assert_eq!(
        r.transports,
        vec![Transport::Mcp, Transport::Cli, Transport::Rest]
    );
    let (outcome, calls) = persist(&w, &event, &r, &config, |t| match t {
        Transport::Mcp => Err(Failure::Unavailable("down".into())),
        Transport::Cli => Err(Failure::MissingExecutable),
        Transport::Rest => Ok(()),
        Transport::Spool => unreachable!("the spool never reaches the attempt"),
    });
    assert_eq!(calls, vec![Transport::Mcp, Transport::Cli, Transport::Rest]);
    assert_eq!(outcome.acknowledged_by, Some(Transport::Rest));
}

#[test]
fn without_the_cli_and_without_a_host_a_write_is_spooled() {
    let dir = tempfile::tempdir().unwrap();
    let config = TransportConfig::default();
    let probe = StaticProbe {
        mcp_connected: true,
        ..StaticProbe::default()
    };
    let r = resolve("ax_remember", true, &config, &probe).unwrap();
    assert_eq!(r.transports, vec![Transport::Mcp, Transport::Spool]);
    assert!(matches!(
        r.exclusion(Transport::Cli),
        Some(Exclusion::Unavailable(_))
    ));
    // Without a host REST is unavailable (ADR-003), for ax_remember (the
    // generic tool route) as for a tool with a dedicated route.
    assert_eq!(
        r.exclusion(Transport::Rest),
        Some(Exclusion::Unavailable("no remote host configured"))
    );
    let rest_capable = resolve("ax_intelligence", true, &config, &probe).unwrap();
    assert_eq!(
        rest_capable.exclusion(Transport::Rest),
        Some(Exclusion::Unavailable("no remote host configured"))
    );

    let mut w = writer(dir.path());
    let event = decision(&mut w);
    let (outcome, calls) = persist(&w, &event, &r, &config, |t| match t {
        Transport::Mcp => Err(Failure::Unavailable("connection refused".into())),
        other => panic!("{other:?} was not resolved and was tried"),
    });
    assert_eq!(calls, vec![Transport::Mcp]);
    assert_eq!(outcome.acknowledged_by, Some(Transport::Spool));
    assert_eq!(outcome.mode, Mode::Offline);
    assert_eq!(stored(&w, &event).event_id, event.event_id);
}

// ---------------------------------------------------------------------------
// 3. REST only
// ---------------------------------------------------------------------------

#[test]
fn rest_only_uses_rest_and_never_a_forbidden_transport() {
    let dir = tempfile::tempdir().unwrap();
    let config = machine_config(dir.path(), r#"{"mcp": false, "cli": false}"#);
    for writes in [false, true] {
        let r = resolve("ax_intelligence", writes, &config, &everything()).unwrap();
        assert_eq!(r.transports, vec![Transport::Rest], "writes {writes}");
        assert_eq!(r.exclusion(Transport::Mcp), Some(Exclusion::Forbidden));
        assert_eq!(r.exclusion(Transport::Cli), Some(Exclusion::Forbidden));
    }
    let r = resolve("ax_intelligence", true, &config, &everything()).unwrap();
    let mut w = writer(dir.path());
    let event = decision(&mut w);
    let (outcome, calls) = persist(&w, &event, &r, &config, |t| match t {
        Transport::Rest => Ok(()),
        other => panic!("{other:?} is forbidden or unresolved and was tried"),
    });
    assert_eq!(calls, vec![Transport::Rest]);
    assert_eq!(outcome.acknowledged_by, Some(Transport::Rest));
    assert_eq!(outcome.mode, Mode::Degraded);
}

#[test]
fn rest_only_without_a_host_is_unavailable_or_spooled_never_forbidden() {
    let dir = tempfile::tempdir().unwrap();
    let config = machine_config(dir.path(), r#"{"mcp": false, "cli": false}"#);
    let probe = StaticProbe {
        rest_host: None,
        ..everything()
    };
    // A capability only REST could carry: nothing is left, and the honest
    // code is `unavailable` (the host may be configured later), not a
    // refusal, and no forbidden transport is offered instead.
    let r = resolve("ax_intelligence", true, &config, &probe).unwrap();
    assert!(r.transports.is_empty());
    assert_eq!(
        r.exclusion(Transport::Rest),
        Some(Exclusion::Unavailable("no remote host configured"))
    );
    assert_eq!(r.error_code(), Some(ErrorCode::Unavailable));

    // A write the spool carries is spooled; MCP and the CLI stay out.
    let r = resolve("ax_remember", true, &config, &probe).unwrap();
    assert_eq!(r.transports, vec![Transport::Spool]);
    let mut w = writer(dir.path());
    let event = decision(&mut w);
    let (outcome, calls) = persist(&w, &event, &r, &config, |t| {
        panic!("{t:?} reached the attempt: only the spool was resolved")
    });
    assert!(calls.is_empty());
    assert_eq!(outcome.acknowledged_by, Some(Transport::Spool));
    assert_eq!(outcome.mode, Mode::Offline);
}

// ---------------------------------------------------------------------------
// 4. All offline
// ---------------------------------------------------------------------------

#[test]
fn all_offline_spools_the_event_with_an_honest_pending_status() {
    let dir = tempfile::tempdir().unwrap();
    let config = TransportConfig::default();
    let r = resolve("ax_remember", true, &config, &StaticProbe::default()).unwrap();
    assert_eq!(r.transports, vec![Transport::Spool]);

    let mut w = writer(dir.path());
    let event = decision(&mut w);
    let (outcome, calls) = persist(&w, &event, &r, &config, |t| {
        panic!("{t:?} is unavailable and was tried")
    });
    assert!(calls.is_empty());
    assert_eq!(outcome.mode, Mode::Offline);
    assert_eq!(outcome.acknowledged_by, Some(Transport::Spool));
    assert_eq!(
        Mode::Offline.status_lines(),
        [
            "AX: OFFLINE",
            "Memory persistence: local event published. Synchronization: pending."
        ]
    );
    let status = w.spool().status(SystemTime::now()).unwrap();
    assert_eq!((status.pending, status.committed), (1, 0), "{status:?}");
    let spooled = stored(&w, &event);
    assert_eq!(spooled.turn_id.as_deref(), Some("turn-1"));
    assert_eq!(
        spooled.source.reason.as_deref(),
        Some("mcp_and_cli_unavailable")
    );
}

#[test]
fn all_offline_with_an_unwritable_spool_is_unpersisted() {
    // The probe already knows: nothing is resolved, and the code is
    // `unavailable`, not a refusal.
    let r = resolve(
        "ax_remember",
        true,
        &TransportConfig::default(),
        &StaticProbe {
            spool_writable: false,
            ..StaticProbe::default()
        },
    )
    .unwrap();
    assert!(r.transports.is_empty());
    assert_eq!(r.error_code(), Some(ErrorCode::Unavailable));

    // The spool fails at write time: its folder is gone.
    let dir = tempfile::tempdir().unwrap();
    let mut w = writer(dir.path());
    let event = decision(&mut w);
    std::fs::remove_dir_all(w.spool().dir(SpoolDir::Pending)).unwrap();
    let outcome = w.persist(
        &event,
        Permissions::default(),
        &mut Availability::default(),
        |_| Err(Failure::Unavailable("down".into())),
        |_| Err(Failure::MissingExecutable),
    );
    assert_eq!(outcome.mode, Mode::Unpersisted);
    assert_eq!(outcome.acknowledged_by, None);
    assert_eq!(
        outcome.attempts.last().map(|a| (a.transport, a.failure)),
        Some((Transport::Spool, Some("unavailable")))
    );
    assert_eq!(Mode::Unpersisted.status_lines()[0], "AX: UNPERSISTED");

    // A full spool is unpersisted as well, and nothing is deleted to make room.
    let dir = tempfile::tempdir().unwrap();
    Spool::init(dir.path(), Some("proj"), Limits::default()).unwrap();
    let tiny = Limits {
        max_storage_bytes: 16,
        ..Limits::default()
    };
    let mut w = Writer::open(dir.path(), Identity::new("claude"), tiny).unwrap();
    let event = decision(&mut w);
    let outcome = w.persist(
        &event,
        Permissions::default(),
        &mut Availability::default(),
        |_| Err(Failure::Unavailable("down".into())),
        |_| Err(Failure::MissingExecutable),
    );
    assert_eq!(outcome.mode, Mode::Unpersisted);
    assert!(!pending_file(&w, &event).exists());
}

// ---------------------------------------------------------------------------
// 7. Interrupted write
// ---------------------------------------------------------------------------

#[test]
fn an_uncertain_write_is_reconciled_before_any_retry() {
    let dir = tempfile::tempdir().unwrap();
    let config = TransportConfig::default();
    let r = resolve("ax_remember", true, &config, &everything()).unwrap();
    assert_eq!(
        r.transports,
        vec![
            Transport::Mcp,
            Transport::Cli,
            Transport::Rest,
            Transport::Spool
        ]
    );
    let mut w = writer(dir.path());
    let event = decision(&mut w);
    let (outcome, calls) = persist(&w, &event, &r, &config, |t| match t {
        Transport::Mcp => Err(Failure::from_error_code(
            ErrorCode::TimeoutUncertain,
            "no answer after send",
        )),
        other => panic!("an uncertain write was repeated over {other:?}"),
    });
    assert_eq!(calls, vec![Transport::Mcp]);
    assert!(outcome.reconcile);
    // Kept under the same id for the import to recognise, never sent
    // anywhere else under a new identity.
    assert_eq!(outcome.acknowledged_by, Some(Transport::Spool));
    let spooled = stored(&w, &event);
    assert_eq!(spooled.event_id, event.event_id);
    assert_eq!(spooled.source.reason.as_deref(), Some("ambiguous_outcome"));

    // The writer looks the operation up by its id and acts on the answer.
    // The transport that answered uncertainly is the last one tried (the
    // spool copy is not an attempt).
    let uncertain = outcome.attempts.last().map(|a| a.transport);
    assert_eq!(uncertain, Some(Transport::Mcp));
    let mut retried = Vec::new();
    for (status, expected) in [
        ("committed", AfterReconcile::Done),
        ("pending", AfterReconcile::Wait),
        ("unknown", AfterReconcile::RetrySameOperation),
        ("conflict", AfterReconcile::Review),
        ("rejected", AfterReconcile::Review),
        ("unauthorized", AfterReconcile::Review),
    ] {
        let step = after_reconcile(status);
        assert_eq!(step, expected, "{status}");
        if step == AfterReconcile::RetrySameOperation {
            // Only now, and only the same operation over the transport that
            // answered uncertainly.
            retried.push((uncertain.unwrap(), event.event_id.clone()));
        }
    }
    assert_eq!(retried, vec![(Transport::Mcp, event.event_id.clone())]);

    // A read that times out has nothing to reconcile and falls through.
    let read = resolve("ax_explore", false, &config, &everything()).unwrap();
    assert_eq!(
        read.transports,
        vec![Transport::Mcp, Transport::Cli, Transport::Rest]
    );
    assert_eq!(
        Failure::from_error_code(ErrorCode::TimeoutUncertain, "t").disposition_for(false),
        ax_offline::Disposition::FallBack
    );
}

// ---------------------------------------------------------------------------
// 8. Refusals stop the chain
// ---------------------------------------------------------------------------

#[test]
fn a_refusal_from_mcp_never_falls_through_to_cli_rest_or_the_spool() {
    let dir = tempfile::tempdir().unwrap();
    let config = TransportConfig::default();
    // ax_intelligence resolves MCP, CLI and REST; ax_remember MCP, CLI, REST
    // and the spool. Together every other transport is behind MCP.
    for capability in ["ax_intelligence", "ax_remember"] {
        let r = resolve(capability, true, &config, &everything()).unwrap();
        assert_eq!(r.first(), Some(Transport::Mcp));
        assert!(r.transports.len() >= 3, "{capability}: {:?}", r.transports);
        for code in [
            ErrorCode::Prohibited,
            ErrorCode::Unauthorised,
            ErrorCode::Unauthenticated,
        ] {
            let mut w = writer(dir.path());
            let event = decision(&mut w);
            let (outcome, calls) = persist(&w, &event, &r, &config, |t| match t {
                Transport::Mcp => Err(Failure::from_error_code(code, "refused")),
                other => panic!("{code:?} from MCP fell through to {other:?}"),
            });
            assert_eq!(calls, vec![Transport::Mcp], "{capability} {code:?}");
            assert_eq!(outcome.mode, Mode::Blocked, "{capability} {code:?}");
            assert_eq!(outcome.acknowledged_by, None);
            assert!(!outcome.reconcile);
            assert!(
                !pending_file(&w, &event).exists(),
                "{capability} {code:?}: a refused write was spooled"
            );
        }
    }
    assert_eq!(Mode::Blocked.status_lines()[0], "AX: BLOCKED");
}

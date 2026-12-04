//! Phase C, C.8 / AC-C.8.4: an agent with nothing but file writes follows the
//! offline procedure that `ax init` seeds into its instructions, and ax
//! accepts what it wrote. Nothing here runs MCP, the CLI or a database.

use ax_offline::{validate_event, Limits, RejectionCode, Spool, SpoolDir};
use ax_policy::OFFLINE_PROCEDURE_SENTENCE;

/// The event an agent writes from the sentence alone: exactly the fields it
/// names, with the example event type and its `body`.
fn event_from_the_instructions(event_id: &str, project_id: &str) -> String {
    format!(
        r#"{{"protocol": "ax.offline", "schema_version": 1, "event_id": "{event_id}",
"event_type": "decision.recorded", "publication": "marker", "project_id": "{project_id}",
"stream_id": "offline:copilot-4f2a", "sequence": 0, "source": {{"agent": "copilot"}},
"payload": {{"body": "Keep the offline spool inside .ax."}}}}"#
    )
}

#[test]
fn a_file_only_agent_following_the_instructions_is_accepted() {
    // The instructions really ask for these exact literals.
    for needle in [
        r#""protocol": "ax.offline""#,
        r#""schema_version": 1"#,
        r#""publication": "marker""#,
        r#""source": {"agent": "<agent>"}"#,
        r#"{"protocol": "ax.offline.ready", "schema_version": 1, "event_id": "<uuid>"}"#,
    ] {
        assert!(OFFLINE_PROCEDURE_SENTENCE.contains(needle), "{needle}");
    }

    let project = tempfile::tempdir().unwrap();
    let (spool, _) = Spool::init(project.path(), Some("proj-9"), Limits::default()).unwrap();
    let pending = spool.dir(SpoolDir::Pending);
    let id = "0d9c8b7a-6f5e-4d3c-8b2a-1f0e9d8c7b6a";
    std::fs::write(
        pending.join(format!("{id}.json")),
        event_from_the_instructions(id, "proj-9"),
    )
    .unwrap();
    std::fs::write(
        pending.join(format!("{id}.ready.json")),
        format!(r#"{{"protocol": "ax.offline.ready", "schema_version": 1, "event_id": "{id}"}}"#),
    )
    .unwrap();

    let found = spool.discover(std::time::SystemTime::now()).unwrap();
    assert_eq!(found.len(), 1);
    let claimed = spool.claim(id, "test").unwrap().unwrap();
    validate_event(&claimed.bytes, id, Some("proj-9"), &Limits::default()).unwrap();
}

#[test]
fn without_a_manifest_the_agent_writes_an_unresolved_project_that_waits() {
    assert!(OFFLINE_PROCEDURE_SENTENCE.contains("offline:unresolved-project"));
    let id = "1d9c8b7a-6f5e-4d3c-8b2a-1f0e9d8c7b6a";
    let bytes = event_from_the_instructions(id, "offline:unresolved-project");
    let err = validate_event(bytes.as_bytes(), id, Some("proj-9"), &Limits::default()).unwrap_err();
    assert_eq!(err.code, RejectionCode::ProjectIdentityUnresolved);
    assert!(
        !err.code.is_permanent(),
        "the event must wait, not be rejected"
    );
}

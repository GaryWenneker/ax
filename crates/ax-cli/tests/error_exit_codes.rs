//! ADR-002 exit statuses on the CLI (P04-R02): `ax tool` exits with the
//! status of a failed tool's cause, and `ax offline status --operation` looks
//! a write up by its operation id before a retry.

mod common;

use common::ax_command;
use serde_json::Value;

/// Run `ax` in `root`: (exit status, stdout, stderr).
fn ax(root: &std::path::Path, args: &[&str]) -> (i32, String, String) {
    let out = ax_command()
        .current_dir(root)
        .args(args)
        .output()
        .expect("spawn ax");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let (status, out, err) = ax(dir.path(), &["init"]);
    assert_eq!(status, 0, "ax init\nstdout {out}\nstderr {err}");
    dir
}

#[test]
fn ax_tool_exits_with_the_status_of_the_cause() {
    let dir = project();
    let root = dir.path();

    let (status, _, err) = ax(root, &["tool", "ax_does_not_exist"]);
    assert_eq!(status, 3, "unknown tool is unsupported: {err}");
    assert!(
        !err.contains('\u{1}'),
        "the code mark is never printed: {err:?}"
    );

    let (status, _, err) = ax(root, &["tool", "ax_remember", "--args", "{}"]);
    assert_eq!(status, 9, "a missing body is invalid: {err}");

    let (status, _, err) = ax(root, &["tool", "ax_status", "--args", "[1]"]);
    assert_eq!(status, 9, "--args that is not an object is invalid: {err}");

    let (status, out, err) = ax(root, &["tool", "ax_status"]);
    assert_eq!(status, 0, "a call that works still exits 0: {out}{err}");
}

#[test]
fn an_operation_is_found_by_its_id_on_every_door() {
    let dir = project();
    let root = dir.path();
    let args = r#"{"body": "Retries reuse the operation id.", "operationId": "op-cli-1"}"#;
    for _ in 0..2 {
        let (status, out, err) = ax(root, &["tool", "ax_remember", "--args", args, "--json"]);
        assert_eq!(status, 0, "{out}{err}");
    }

    let (status, out, err) = ax(
        root,
        &["offline", "status", "--operation", "op-cli-1", "--json"],
    );
    assert_eq!(status, 0, "{out}{err}");
    let value: Value = serde_json::from_str(&out).expect("JSON status");
    assert_eq!(value["status"], "committed", "{value}");
    assert_eq!(value["eventType"], "memory.created", "{value}");

    let (status, out, err) = ax(
        root,
        &[
            "tool",
            "ax_remember",
            "--args",
            r#"{"action": "status", "operationId": "op-cli-1"}"#,
            "--json",
        ],
    );
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("committed"), "{out}");

    let (status, out, _) = ax(
        root,
        &[
            "offline",
            "status",
            "--operation",
            "never-written",
            "--json",
        ],
    );
    assert_eq!(status, 0);
    let value: Value = serde_json::from_str(&out).expect("JSON status");
    assert_eq!(value["status"], "unknown", "{value}");
    assert_eq!(value["committed"], false);

    let (status, _, err) = ax(root, &["offline", "status", "--operation", "../x"]);
    assert_eq!(status, 9, "a bad operation id is invalid: {err}");
}

/// P04-R04 (P04.H scenarios 7 and 9): the exit codes the CLI really returns
/// classify back into the transport chain with the right disposition, and a
/// lookup by operation id decides what follows an uncertain write.
#[test]
fn cli_exit_codes_and_operation_lookups_drive_the_chain() {
    use ax_offline::{after_reconcile, AfterReconcile, Disposition, Failure};

    let dir = project();
    let root = dir.path();

    // An unknown tool is `unsupported` (an older ax): the chain may try the
    // next transport.
    let (status, _, err) = ax(root, &["tool", "ax_does_not_exist"]);
    let failure = Failure::from_cli_exit(status, &err);
    assert_eq!(failure.error_code().as_str(), "unsupported", "{err}");
    assert_eq!(failure.disposition(), Disposition::FallBack);

    // Rejected arguments are `invalid`: the chain stops, no other transport
    // gets the call.
    let (status, _, err) = ax(root, &["tool", "ax_remember", "--args", "{}"]);
    let failure = Failure::from_cli_exit(status, &err);
    assert_eq!(failure.error_code().as_str(), "invalid", "{err}");
    assert_eq!(failure.disposition(), Disposition::Stop);

    // Every taxonomy exit code the CLI can return (3 to 11) maps back to the
    // code that produces it. (Read through ax-offline, so this file does not
    // link the in-process MCP engine; the CLI runs isolated above.)
    for exit in 3..=11 {
        let code = ax_offline::transport::error_code_from_cli_exit(exit)
            .unwrap_or_else(|| panic!("exit {exit} has no taxonomy code"));
        assert_eq!(code.cli_exit_code(), exit, "{}", code.as_str());
    }

    // Reconciliation: a committed operation is never written again; an
    // unknown one may be retried under the same id.
    let args = r#"{"body": "Reconciled before any retry.", "operationId": "op-r4-1"}"#;
    let (status, out, err) = ax(root, &["tool", "ax_remember", "--args", args, "--json"]);
    assert_eq!(status, 0, "{out}{err}");
    for (operation, expected) in [
        ("op-r4-1", AfterReconcile::Done),
        ("op-r4-never-written", AfterReconcile::RetrySameOperation),
    ] {
        let (status, out, err) = ax(
            root,
            &["offline", "status", "--operation", operation, "--json"],
        );
        assert_eq!(status, 0, "{out}{err}");
        let value: Value = serde_json::from_str(&out).expect("JSON status");
        let answer = value["status"].as_str().expect("a status");
        assert_eq!(after_reconcile(answer), expected, "{value}");
    }
}

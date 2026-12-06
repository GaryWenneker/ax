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

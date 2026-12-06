//! P04-C01: the transports configuration is reported by `ax status` (OD-15),
//! and the `ax tool` id flags reach a tool only under the key it reads
//! (P04-R05-F04).

mod common;

use common::ax_command;
use serde_json::{json, Value};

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

/// Set the project's `"transports"` object, keeping the rest of `ax.json`.
fn set_transports(root: &std::path::Path, transports: Value) {
    let path = root.join("ax.json");
    let mut config: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));
    config["transports"] = transports;
    std::fs::write(&path, config.to_string()).unwrap();
}

fn names(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("a list: {value}"))
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

#[test]
fn ax_status_reports_the_effective_transports_and_the_cli_executable() {
    let dir = project();
    let root = dir.path();

    let (status, out, err) = ax(root, &["status", "--json"]);
    assert_eq!(status, 0, "{out}{err}");
    let value: Value = serde_json::from_str(&out).expect("JSON status");
    let transports = &value["transports"];
    assert_eq!(
        names(&transports["order"]),
        ["mcp", "cli", "rest", "offline"],
        "{transports}"
    );
    assert!(names(&transports["forbidden"]).is_empty(), "{transports}");
    assert_eq!(transports["configured"], false, "{transports}");
    assert!(
        transports["cli"]["path"]
            .as_str()
            .is_some_and(|p| !p.is_empty()),
        "{transports}"
    );

    set_transports(root, json!({ "offline": false, "rest": false }));
    let (status, out, err) = ax(root, &["status", "--json"]);
    assert_eq!(status, 0, "{out}{err}");
    let value: Value = serde_json::from_str(&out).expect("JSON status");
    let transports = &value["transports"];
    assert_eq!(names(&transports["order"]), ["mcp", "cli"], "{transports}");
    assert_eq!(
        names(&transports["forbidden"]),
        ["rest", "offline"],
        "{transports}"
    );
    assert_eq!(transports["configured"], true, "{transports}");
    assert!(
        names(&transports["sources"])
            .iter()
            .any(|p| p.ends_with("ax.json")),
        "{transports}"
    );

    let (status, out, err) = ax(root, &["status"]);
    assert_eq!(status, 0, "{out}{err}");
    for needle in ["Transports", "mcp > cli", "rest, offline", "CLI executable"] {
        assert!(out.contains(needle), "{needle}: {out}");
    }
}

#[test]
fn a_tool_that_takes_no_such_id_refuses_the_flag() {
    let dir = project();
    let root = dir.path();

    // ax_remember binds the chat's own turn: a turn id would be dropped.
    let (status, out, err) = ax(
        root,
        &[
            "tool",
            "ax_remember",
            "--turn",
            "turn-7",
            "--args",
            r#"{"body": "Ids survive the move to the CLI."}"#,
        ],
    );
    assert_eq!(status, 9, "{out}{err}");
    assert!(err.contains("--turn"), "{err}");
    assert!(
        err.contains("ax_spec_revise"),
        "names the tools that take it: {err}"
    );

    // `turn` on ax_recall is a filter: the flag must not narrow the results.
    let (status, out, err) = ax(
        root,
        &[
            "tool",
            "ax_recall",
            "--turn",
            "turn-7",
            "--args",
            r#"{"query": "ids"}"#,
        ],
    );
    assert_eq!(status, 9, "{out}{err}");

    let (status, out, err) = ax(root, &["tool", "ax_status", "--agent-chat-id", "chat-77"]);
    assert_eq!(status, 9, "{out}{err}");
    assert!(err.contains("--agent-chat-id"), "{err}");

    // Nothing was stored by the refused write.
    let (status, out, err) = ax(
        root,
        &["tool", "ax_recall", "--args", r#"{"query": "Ids survive"}"#],
    );
    assert_eq!(status, 0, "{out}{err}");
    assert!(!out.contains("Ids survive the move"), "{out}");
}

#[test]
fn the_agent_chat_id_reaches_the_session_record() {
    let dir = project();
    let root = dir.path();
    let (status, out, err) = ax(
        root,
        &[
            "tool",
            "ax_preflight",
            "--session",
            "chat-binding-1",
            "--agent-chat-id",
            "client-chat-77",
            "--args",
            r#"{"prompt": "Where do transports get configured?"}"#,
        ],
    );
    assert_eq!(status, 0, "{out}{err}");

    let (status, out, err) = ax(root, &["tool", "ax_sessions", "--json"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("client-chat-77"), "{out}");
}

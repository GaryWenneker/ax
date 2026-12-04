//! SPEC-07 U4, `cli-mcp-parity`: the CLI has the operations phase 07 adds to
//! the admin's `ax_orchestration`: `--create` and `--based-on` on the
//! schedule and workflow saves, `ax workflow delete` and `ax audit`.

mod common;

use common::run_ax_env;
use std::path::Path;

fn ax(root: &Path, args: &[&str]) -> (i32, String, String) {
    run_ax_env(root, args, None, &[])
}

fn ok(root: &Path, args: &[&str]) -> String {
    let (code, out, err) = ax(root, args);
    assert_eq!(code, 0, "ax {}: {out}{err}", args.join(" "));
    out
}

fn refused(root: &Path, args: &[&str]) -> String {
    let (code, out, err) = ax(root, args);
    assert_ne!(code, 0, "ax {} was accepted: {out}", args.join(" "));
    format!("{out}{err}")
}

#[test]
fn saves_refuse_a_taken_id_and_a_changed_version_and_workflows_are_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", &root.display().to_string()]);
    ok(root, &["settings", "set", "orchestration.enabled=true"]);
    let write = |name: &str, body: &str| {
        let path = root.join(name);
        std::fs::write(&path, body).unwrap();
        path.to_string_lossy().into_owned()
    };
    let agent = write(
        "agent.json",
        r#"{"id": "helper", "name": "helper", "vendor": "claude"}"#,
    );
    ok(root, &["agent", "create", &agent]);

    // Schedules.
    let first = write(
        "s1.json",
        r#"{"id": "nightly", "agent": "helper", "trigger": {"kind": "manual"}, "prompt": "a"}"#,
    );
    let second = write(
        "s2.json",
        r#"{"id": "nightly", "agent": "helper", "trigger": {"kind": "manual"}, "prompt": "b"}"#,
    );
    let third = write(
        "s3.json",
        r#"{"id": "nightly", "agent": "helper", "trigger": {"kind": "manual"}, "prompt": "c"}"#,
    );
    ok(root, &["schedule", "create", &first, "--create"]);
    let taken = refused(root, &["schedule", "create", &second, "--create"]);
    assert!(
        taken.contains("exists:") && taken.contains("nightly"),
        "{taken}"
    );
    ok(root, &["schedule", "update", &second, "--based-on", "1"]);
    let stale = refused(root, &["schedule", "update", &third, "--based-on", "1"]);
    assert!(
        stale.contains("conflict:") && stale.contains("version 2"),
        "{stale}"
    );
    let both = refused(
        root,
        &["schedule", "update", &third, "--create", "--based-on", "2"],
    );
    assert!(
        both.contains("--create") || both.contains("--based-on"),
        "{both}"
    );

    // Workflows: create, a taken id, delete, a missing one.
    let flow = write(
        "flow.json",
        r#"{"id": "review", "nodes": [{"id": "ask", "kind": "approval"}]}"#,
    );
    ok(root, &["workflow", "create", &flow, "--create"]);
    let taken = refused(root, &["workflow", "create", &flow, "--create"]);
    assert!(
        taken.contains("exists:") && taken.contains("review"),
        "{taken}"
    );
    let deleted = ok(root, &["workflow", "delete", "review"]);
    assert!(deleted.contains("review"), "{deleted}");
    let listed = ok(root, &["workflow", "list", "--json"]);
    assert_eq!(listed.trim(), "[]", "{listed}");
    let missing = refused(root, &["workflow", "delete", "review"]);
    assert!(missing.contains("review"), "{missing}");

    // The audit trail, newest first, as the admin reads it.
    let audit = ok(root, &["audit", "--json", "--limit", "3"]);
    let entries: serde_json::Value = serde_json::from_str(&audit).unwrap();
    let entries = entries.as_array().unwrap();
    assert!(entries.len() <= 3, "{audit}");
    assert_eq!(entries[0]["action"], "workflow.delete", "{audit}");
    assert_eq!(entries[0]["subject"], "review", "{audit}");
}

/// SPEC-07 C1, `cli-mcp-parity`: with the module off, a read of stored data
/// still shows it and says the module is off, as `ax_orchestration` does.
#[test]
fn a_read_while_the_module_is_off_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", &root.display().to_string()]);
    ok(root, &["settings", "set", "orchestration.enabled=true"]);
    let path = root.join("s.json");
    std::fs::write(
        &path,
        r#"{"id": "helper", "name": "helper", "vendor": "claude"}"#,
    )
    .unwrap();
    ok(root, &["agent", "create", &path.to_string_lossy()]);
    std::fs::write(
        &path,
        r#"{"id": "nightly", "agent": "helper", "trigger": {"kind": "manual"}, "prompt": "a"}"#,
    )
    .unwrap();
    ok(
        root,
        &["schedule", "create", &path.to_string_lossy(), "--create"],
    );
    let (_, _, on) = ax(root, &["schedule", "list"]);
    assert!(!on.contains("is off"), "{on}");
    // This project only: the machine setting is shared with the other tests.
    ok(
        root,
        &["settings", "set", "orchestration.project.enabled=false"],
    );
    let (code, out, err) = ax(root, &["schedule", "list"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("nightly"), "{out}");
    assert!(
        err.contains("Only reading and stopping what is stored"),
        "{err}"
    );
}

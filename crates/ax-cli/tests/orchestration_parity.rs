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

/// SPEC-08 U10, `cli-mcp-parity`: `ax agent preview`, `ax agent validate`
/// with the checks of a save, and `ax agent context-options`.
#[test]
fn agents_are_previewed_validated_and_their_context_options_listed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", &root.display().to_string()]);
    ok(root, &["settings", "set", "orchestration.enabled=true"]);
    let write = |name: &str, body: &str| {
        let path = root.join(name);
        std::fs::write(&path, body).unwrap();
        path.to_string_lossy().into_owned()
    };
    let base = write(
        "base.json",
        r#"{"id": "base", "name": "base", "vendor": "claude", "budget": {"maxCostUsd": 2.5}}"#,
    );
    ok(root, &["agent", "create", &base]);
    let child = write(
        "child.yaml",
        "id: child\nname: child\nparent: base\nmodel: sonnet\n",
    );
    let shown: serde_json::Value = serde_json::from_str(&ok(
        root,
        &[
            "agent", "preview", "--file", &child, "--prompt", "hello", "--json",
        ],
    ))
    .unwrap();
    assert_eq!(shown["origins"]["model"][0]["id"], "child", "{shown}");
    assert_eq!(shown["origins"]["vendor"][0]["id"], "base", "{shown}");
    assert_eq!(shown["cost"]["boundUsd"], 2.5, "{shown}");
    assert_eq!(shown["readiness"]["runnable"], false, "{shown}");
    // Review 08-4: a JSON or YAML definition on stdin (`-`) is read once.
    for input in [
        r#"{"id": "piped", "name": "piped", "vendor": "claude"}"#,
        "id: piped\nname: piped\nvendor: claude\n",
    ] {
        let (code, out, err) = run_ax_env(root, &["agent", "validate", "-"], Some(input), &[]);
        assert_eq!(code, 0, "validate -: {out}{err}");
        let (code, out, err) = run_ax_env(
            root,
            &["agent", "preview", "--file", "-", "--json"],
            Some(input),
            &[],
        );
        assert_eq!(code, 0, "preview --file -: {out}{err}");
    }
    // Review 08-2: a vendor whose command is not found is not ready, as the
    // vendors readiness says (a PATH without it).
    let empty = tempfile::tempdir().unwrap();
    let (code, out, err) = run_ax_env(
        root,
        &["agent", "preview", "base", "--json"],
        None,
        &[("PATH", empty.path().as_os_str())],
    );
    assert_eq!(code, 0, "{err}");
    let missing: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        missing["readiness"]["blockers"]
            .to_string()
            .contains("not installed"),
        "{missing}"
    );
    let text = ok(root, &["agent", "preview", "base"]);
    assert!(text.contains("NOT enforced"), "{text}");
    assert!(text.contains("disabled"), "{text}");

    // Validation makes the checks of a save: a missing parent and a nested
    // unknown key are named, and nothing is stored.
    assert!(ok(root, &["agent", "validate", &child]).contains("valid"));
    let orphan = write("orphan.yaml", "id: orphan\nname: orphan\nparent: ghost\n");
    let refused_orphan = refused(root, &["agent", "validate", &orphan]);
    assert!(refused_orphan.contains("ghost"), "{refused_orphan}");
    let colour = write(
        "colour.yaml",
        "id: colour\nname: colour\npermissions:\n  colour: red\n",
    );
    let unknown = refused(root, &["agent", "validate", &colour]);
    assert!(unknown.contains("permissions.colour"), "{unknown}");
    let listed = ok(root, &["agent", "list", "--json"]);
    assert!(
        !listed.contains("orphan") && !listed.contains("\"child\""),
        "{listed}"
    );

    let options: serde_json::Value =
        serde_json::from_str(&ok(root, &["agent", "context-options", "--json"])).unwrap();
    assert!(options["rules"].as_array().is_some(), "{options}");
    assert!(options["memoryTags"].as_array().is_some(), "{options}");
}

/// SPEC-08 U4, U9, `cli-mcp-parity`: preview and validate take a policy agent
/// file (frontmatter and body), the `item` the remote actions take.
#[test]
fn a_policy_agent_file_is_previewed_and_validated_as_a_save_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", &root.display().to_string()]);
    ok(root, &["settings", "set", "orchestration.enabled=true"]);
    let write = |name: &str, body: &str| {
        let path = root.join(name);
        std::fs::write(&path, body).unwrap();
        path.to_string_lossy().into_owned()
    };
    let drafted = write(
        "drafted.md",
        "---\nname: drafted\ndescription: Reviews drafts\nvendor: claude\nmaxTurns: 7\nx-team: kept\n---\n\nYou review drafts.\n",
    );
    let shown: serde_json::Value = serde_json::from_str(&ok(
        root,
        &["agent", "preview", "--file", &drafted, "--json"],
    ))
    .unwrap();
    assert_eq!(shown["resolved"]["id"], "drafted", "{shown}");
    assert_eq!(
        shown["resolved"]["instructions"], "You review drafts.",
        "{shown}"
    );
    assert_eq!(shown["limits"]["maxTurns"], 7, "{shown}");
    assert!(ok(root, &["agent", "validate", &drafted]).contains("valid"));
    let missing = write(
        "missing.md",
        "---\nname: missing\ndescription: Names a missing skill\nskills: [no-such-skill]\n---\n\nBody.\n",
    );
    let refused_missing = refused(root, &["agent", "validate", &missing]);
    assert!(
        refused_missing.contains("no-such-skill"),
        "{refused_missing}"
    );
    let listed = ok(root, &["agent", "list", "--json"]);
    assert!(!listed.contains("drafted"), "{listed}");
}

/// SPEC-08 U5, U10, `cli-mcp-parity`: `ax agent restore --based-on` and
/// `ax vendor readiness` (authentication not checked).
#[test]
fn restore_checks_based_on_and_vendors_report_readiness() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", &root.display().to_string()]);
    ok(root, &["settings", "set", "orchestration.enabled=true"]);
    let write = |name: &str, body: &str| {
        let path = root.join(name);
        std::fs::write(&path, body).unwrap();
        path.to_string_lossy().into_owned()
    };
    ok(
        root,
        &[
            "agent",
            "create",
            &write("a1.yaml", "id: base\nname: base\nmodel: one\n"),
        ],
    );
    ok(
        root,
        &[
            "agent",
            "update",
            "base",
            &write("a2.yaml", "id: base\nname: base\nmodel: two\n"),
        ],
    );
    let stale = refused(root, &["agent", "restore", "base", "1", "--based-on", "1"]);
    assert!(
        stale.contains("conflict") || stale.contains("version 2"),
        "{stale}"
    );
    let restored = ok(root, &["agent", "restore", "base", "1", "--based-on", "2"]);
    assert!(restored.contains("v3"), "{restored}");

    let rows: serde_json::Value =
        serde_json::from_str(&ok(root, &["vendor", "readiness", "--json"])).unwrap();
    let rows = rows.as_array().unwrap();
    assert!(
        rows.iter()
            .all(|row| row["authentication"] == "not checked"),
        "{rows:?}"
    );
    let cursor = rows.iter().find(|row| row["vendor"] == "cursor").unwrap();
    assert_eq!(cursor["runnable"], false, "{cursor}");
    let text = ok(root, &["vendor", "readiness"]);
    assert!(text.contains("not checked"), "{text}");
}

/// SPEC-09 U10, `cli-mcp-parity`: `ax schedule duplicate <id> <new-id>`
/// (the twin of `scheduleDuplicate`) and `ax schedule show` with the last
/// fire attempt (the twin of `scheduleShow`).
#[test]
fn schedules_are_duplicated_and_show_their_last_fire() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", &root.display().to_string()]);
    ok(root, &["settings", "set", "orchestration.enabled=true"]);
    let write = |name: &str, body: &str| {
        let path = root.join(name);
        std::fs::write(&path, body).unwrap();
        path.to_string_lossy().into_owned()
    };
    ok(
        root,
        &[
            "agent",
            "create",
            &write(
                "agent.json",
                r#"{"id": "helper", "name": "helper", "vendor": "claude"}"#,
            ),
        ],
    );
    let body = write(
        "s.json",
        r#"{"id": "nightly", "agent": "helper", "trigger": {"kind": "manual"}, "prompt": "a", "priority": 3}"#,
    );
    ok(root, &["schedule", "create", &body]);
    let copied = ok(root, &["schedule", "duplicate", "nightly", "nightly-2"]);
    assert!(copied.contains("nightly-2"), "{copied}");
    assert!(copied.contains("paused"), "{copied}");
    let shown: serde_json::Value =
        serde_json::from_str(&ok(root, &["schedule", "show", "nightly-2", "--json"])).unwrap();
    assert_eq!(shown["enabled"], false, "{shown}");
    assert_eq!(shown["schedule"]["priority"], 3, "{shown}");
    assert_eq!(shown["schedule"]["prompt"], "a", "{shown}");
    let taken = refused(root, &["schedule", "duplicate", "nightly", "nightly-2"]);
    assert!(
        taken.contains("exists:") && taken.contains("nightly-2"),
        "{taken}"
    );

    // The agent is disabled, so a trigger is refused; show says why.
    refused(root, &["schedule", "trigger", "nightly"]);
    let text = ok(root, &["schedule", "show", "nightly"]);
    assert!(text.contains("Last fire"), "{text}");
    assert!(text.contains("refused"), "{text}");
    assert!(text.contains("helper"), "{text}");
    let shown: serde_json::Value =
        serde_json::from_str(&ok(root, &["schedule", "show", "nightly", "--json"])).unwrap();
    assert_eq!(shown["lastFire"]["outcome"], "refused", "{shown}");
}

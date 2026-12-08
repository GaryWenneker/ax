//! `ax capabilities` through the real binary (AX-SPEC-INTELLIGENCE-001
//! P12.B, P12-R06): the JSON shape is the discovery answer of
//! `ax_mcp::capabilities::build` with the CLI as the surface, and an unknown
//! capability or operation is an invalid argument (exit 9).

mod common;

use ax_mcp::capabilities::{self, Facts, Filter, Surface};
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

fn ax_json(root: &std::path::Path, args: &[&str]) -> Value {
    let (status, out, err) = ax(root, args);
    assert_eq!(status, 0, "{args:?}\nstdout {out}\nstderr {err}");
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("not JSON ({e}): {out}\nstderr {err}"))
}

/// The `id` of every row of `list`.
fn ids(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap_or_else(|| panic!("not a list: {list}"))
        .iter()
        .map(|row| row["id"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[test]
fn the_json_answer_is_the_discovery_answer_with_the_cli_surface() {
    // In-process MCP code reads the home of this process: keep it temporary.
    common::isolated_home();
    let dir = tempfile::tempdir().unwrap();
    let answer = ax_json(dir.path(), &["capabilities", "--json"]);
    let expected = capabilities::build(&Facts::defaults(Surface::Cli), &Filter::default()).unwrap();

    assert_eq!(answer["surface"], json!("cli"), "{answer}");
    assert_eq!(answer["detail"], json!(false));
    assert_eq!(answer["discoveryVersion"], expected["discoveryVersion"]);
    for key in [
        "text",
        "build",
        "config",
        "transports",
        "states",
        "commonErrors",
    ] {
        assert!(answer.get(key).is_some(), "{key} missing: {answer}");
    }
    assert_eq!(answer["states"], expected["states"]);
    assert_eq!(answer["commonErrors"], expected["commonErrors"]);
    assert_eq!(answer["build"], expected["build"]);
    assert_eq!(ids(&answer["capabilities"]), ids(&expected["capabilities"]));
    assert_eq!(ids(&answer["parity"]), ids(&expected["parity"]));
    assert_eq!(answer["deferred"], expected["deferred"]);
    for row in answer["capabilities"].as_array().unwrap() {
        for key in ["id", "version", "state", "tier", "scope", "idempotent"] {
            assert!(row.get(key).is_some(), "{key} missing: {row}");
        }
    }

    // A filter narrows the answer to one capability, in full.
    let one = ax_json(
        dir.path(),
        &[
            "capabilities",
            "--capability",
            "ax_learned_memory",
            "--json",
        ],
    );
    assert_eq!(ids(&one["capabilities"]), vec!["ax_learned_memory"]);
    assert_eq!(one["detail"], json!(true));
    assert_eq!(one["filter"]["capability"], json!("ax_learned_memory"));

    let one = ax_json(
        dir.path(),
        &["capabilities", "--operation", "memory", "--json"],
    );
    assert_eq!(ids(&one["parity"]), vec!["memory"]);

    // The summary names the counts.
    let (status, out, err) = ax(dir.path(), &["capabilities"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("capabilities"), "{out}");
}

#[test]
fn an_unknown_capability_or_operation_exits_9() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &["capabilities", "--capability", "ax_nope"][..],
        &["capabilities", "--capability", "ax_nope", "--json"][..],
        &["capabilities", "--operation", "nope"][..],
        &["capabilities", "--operation", "nope", "--json"][..],
    ] {
        let (status, out, err) = ax(dir.path(), args);
        assert_eq!(status, 9, "{args:?}\nstdout {out}\nstderr {err}");
        assert!(err.contains("invalid"), "{args:?}: {err}");
    }
}

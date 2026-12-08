//! The parity matrix on the CLI through the real binary (P12-R06):
//! `ax instructions --parity` prints the MCP matrix, every CLI mapping of the
//! matrix is a command clap knows, a deferred `ax learned-memory` phrase
//! answers `unsupported` (exit 3) with its deferral message and is no
//! command, and a native command agrees with `ax tool <id>`.

mod common;

use ax_mcp::capabilities;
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

/// `(proposed CLI words, message)` of every operation that is not built:
/// the deferred ones (`ax_capability::DEFERRED_OPERATIONS`) and the
/// unsupported ones (`UNSUPPORTED_OPERATIONS`, P12-SV-F02), as discovery
/// lists them.
fn deferred() -> Vec<(String, String)> {
    // In-process MCP code reads the home of this process: keep it temporary.
    common::isolated_home();
    let list: Vec<(String, String)> = capabilities::deferred_operations()
        .iter()
        .chain(capabilities::unsupported_operations().iter())
        .map(|d| {
            (
                d["proposedCli"].as_str().unwrap().to_string(),
                d["message"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert!(!list.is_empty(), "no deferred operations");
    list
}

/// An initialized project.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let (status, out, err) = ax(dir.path(), &["init"]);
    assert_eq!(status, 0, "ax init\nstdout {out}\nstderr {err}");
    dir
}

#[test]
fn the_parity_json_is_the_mcp_parity_matrix() {
    // In-process MCP code reads the home of this process: keep it temporary.
    common::isolated_home();
    let dir = tempfile::tempdir().unwrap();
    let answer = ax_json(dir.path(), &["instructions", "--parity", "--json"]);
    assert_eq!(answer["transports"], json!(["mcp", "cli", "rest"]));
    assert_eq!(
        answer["operations"],
        Value::Array(capabilities::parity_matrix())
    );
    assert_eq!(
        answer["deferred"],
        Value::Array(capabilities::deferred_operations())
    );
    assert_eq!(
        answer["unsupported"],
        Value::Array(capabilities::unsupported_operations())
    );

    let (status, out, err) = ax(dir.path(), &["instructions", "--parity"]);
    assert_eq!(status, 0, "{err}");
    assert_eq!(out, capabilities::parity_markdown());
}

/// The words after `ax` of a CLI mapping text, up to the first flag.
fn command_words(text: &str) -> Vec<String> {
    text.strip_prefix("ax ")
        .unwrap_or_else(|| panic!("a CLI mapping starts with `ax `: {text}"))
        .split_whitespace()
        .take_while(|word| !word.starts_with('-'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_cli_mapping_of_the_matrix_is_a_command() {
    // In-process MCP code reads the home of this process: keep it temporary.
    common::isolated_home();
    let dir = tempfile::tempdir().unwrap();
    let mut checked = 0;
    for op in capabilities::parity_matrix() {
        let cli = &op["cli"];
        let texts: Vec<String> = match cli["kind"].as_str() {
            Some("mapping") => cli["mappings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| {
                    m["mapping"]
                        .as_str()
                        .unwrap_or_else(|| panic!("{} has no CLI mapping: {op}", op["id"]))
                        .to_string()
                })
                .collect(),
            Some("command") => cli["commands"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c.as_str().unwrap().to_string())
                .collect(),
            Some("exception") => {
                assert!(
                    !cli["reason"].as_str().unwrap_or("").trim().is_empty(),
                    "{op}"
                );
                Vec::new()
            }
            other => panic!("unknown binding kind {other:?}: {op}"),
        };
        for text in texts {
            let mut args = command_words(&text);
            args.push("--help".into());
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let (status, out, err) = ax(dir.path(), &args);
            assert_eq!(
                status, 0,
                "`{text}` is no command\nstdout {out}\nstderr {err}"
            );
            checked += 1;
        }
    }
    assert!(checked >= 15, "only {checked} CLI mappings checked");
}

#[test]
fn a_deferred_phrase_answers_unsupported_with_exit_3() {
    let dir = tempfile::tempdir().unwrap();
    for (proposed, message) in deferred() {
        let words: Vec<&str> = proposed.split_whitespace().collect();
        let mut with_json = words.clone();
        with_json.push("--json");
        for args in [words.clone(), with_json] {
            let (status, out, err) = ax(dir.path(), &args);
            assert_eq!(
                status, 3,
                "ax {proposed} must answer unsupported\nstdout {out}\nstderr {err}"
            );
            assert!(err.contains(&message), "ax {proposed}: {err}");
            assert!(out.is_empty(), "{out}");
        }
    }

    // P12-SV-F03: a leading flag does not turn it into a usage error.
    let (proposed, message) = deferred().remove(0);
    let mut args = vec!["--json"];
    args.extend(proposed.split_whitespace());
    let (status, _, err) = ax(dir.path(), &args);
    assert_eq!(status, 3, "ax --json {proposed}: {err}");
    assert!(err.contains(&message), "ax --json {proposed}: {err}");

    // A real usage error is still clap's (exit 2).
    let (status, _, err) = ax(dir.path(), &["learned-memory", "no-such-word"]);
    assert_eq!(status, 2, "{err}");
}

#[test]
fn no_deferred_word_is_a_command_in_the_help() {
    let dir = tempfile::tempdir().unwrap();
    let (status, help, err) = ax(dir.path(), &["learned-memory", "--help"]);
    assert_eq!(status, 0, "{err}");
    let commands: Vec<&str> = help
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert!(commands.contains(&"status"), "{help}");
    for (proposed, _) in deferred() {
        let word = proposed
            .strip_prefix("learned-memory ")
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or_else(|| panic!("{proposed}"));
        assert!(
            !commands.contains(&word),
            "`{word}` is listed as a command:\n{help}"
        );
    }
}

/// The value a reply of `ax tool <id> --json` carries.
fn structured(reply: &Value) -> &Value {
    reply
        .get("structuredContent")
        .unwrap_or_else(|| panic!("no structuredContent: {reply}"))
}

#[test]
fn a_native_command_agrees_with_ax_tool() {
    let dir = project();
    let root = dir.path();

    let native = ax_json(root, &["learned-memory", "status", "--json"]);
    let reply = ax_json(
        root,
        &[
            "tool",
            "ax_learned_memory",
            "--args",
            r#"{"action":"status"}"#,
            "--json",
        ],
    );
    let tool = structured(&reply);
    for key in ["enabled", "store_exists", "limits"] {
        assert!(native.get(key).is_some(), "{key}: {native}");
        assert_eq!(
            native[key], tool[key],
            "{key}\nnative {native}\ntool {tool}"
        );
    }

    let native = ax_json(root, &["capabilities", "--json"]);
    let reply = ax_json(root, &["tool", "ax_capabilities", "--json"]);
    let tool = structured(&reply);
    let ids = |value: &Value, key: &str| -> Vec<String> {
        value[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key}: {value}"))
            .iter()
            .map(|row| row["id"].as_str().unwrap_or_default().to_string())
            .collect()
    };
    assert_eq!(ids(&native, "capabilities"), ids(tool, "capabilities"));
    assert_eq!(ids(&native, "parity"), ids(tool, "parity"));
    assert_eq!(native["deferred"], tool["deferred"]);
    assert_eq!(native["build"], tool["build"]);
}

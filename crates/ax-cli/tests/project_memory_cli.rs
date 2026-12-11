//! Project memory (`ax notes`, `ax remember --topic`) and the history filters,
//! as the CLI gives them.

mod common;

use common::ax_command;

fn run(root: &std::path::Path, args: &[&str]) -> String {
    let out = ax_command().current_dir(root).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "ax {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn notes_are_written_shown_and_reach_the_preflight() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"]);
    run(
        root,
        &[
            "notes",
            "set",
            "Release flow",
            "--description",
            "How this project is released",
            "--body",
            "Run the Release workflow by hand.",
        ],
    );
    run(
        root,
        &[
            "notes",
            "append",
            "release-flow",
            "Publish the site after each release",
        ],
    );
    run(
        root,
        &[
            "remember",
            "Releases are cut from main only",
            "--kind",
            "decision",
            "--topic",
            "release-flow",
        ],
    );
    let index = std::fs::read_to_string(root.join(".agents/memory/MEMORY.md")).unwrap();
    assert!(
        index.contains("[release-flow](release-flow.md) — How this project is released"),
        "{index}"
    );
    let shown = run(root, &["notes", "show", "release-flow"]);
    assert!(
        shown.contains("Publish the site after each release"),
        "{shown}"
    );
    assert!(shown.contains("Releases are cut from main only"), "{shown}");
    let block = run(root, &["notes", "preflight", "how do we release?"]);
    assert!(block.contains("## release-flow"), "{block}");
    let json = run(root, &["notes", "--json"]);
    let value: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
    assert_eq!(value["count"], 1);
    run(root, &["notes", "delete", "release-flow"]);
    assert!(run(root, &["notes"]).contains("No project memory yet"));
}

#[test]
fn history_takes_the_new_filters_and_recall_takes_periods_in_words() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"]);
    for args in [
        vec!["history", "last week", "--agent", "copilot"],
        vec!["history", "gisteren", "--folder", "nowhere-xyz"],
        vec!["history", "--since", "last 3 days", "--commit", "abc1234"],
        vec![
            "history",
            "vorige week",
            "--from-session",
            "no-such-session",
        ],
        vec!["recall", "release", "--since", "vorige week"],
        vec![
            "recall",
            "release",
            "--since",
            "2026-01-01",
            "--until",
            "2026-01-02",
        ],
    ] {
        run(root, &args);
    }
    let bad = ax_command()
        .current_dir(root)
        .args(["recall", "x", "--since", "someday"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
}

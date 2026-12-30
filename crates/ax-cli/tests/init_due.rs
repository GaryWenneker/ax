//! A newer ax asks for `ax init` until it ran, and a CLI turn that was never finished
//! hands its last checkpoint to the next preflight.

mod common;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn ax(cwd: &Path, home: &Path, args: &[&str], input: &str) -> String {
    let mut cmd = Command::new(common::ax_bin());
    common::isolate(&mut cmd, home);
    let mut child = cmd
        .env("AX_INIT_IDES", "none")
        .current_dir(cwd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "ax {args:?}: {text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}

fn project(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let (home, project) = (dir.join("home"), dir.join("proj"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("main.rs"), "fn main() {}\n").unwrap();
    ax(&project, &home, &["init", ".", "--non-interactive"], "");
    (home, project)
}

#[test]
fn a_newer_ax_asks_for_init_until_it_ran() {
    let dir = tempfile::tempdir().unwrap();
    let (home, project) = project(dir.path());
    let stamp = project.join(".ax/init-version");
    let current = std::fs::read_to_string(&stamp).unwrap();
    assert!(!ax(&project, &home, &["status"], "").contains("ax init --all"));

    std::fs::write(&stamp, "2026.1.0").unwrap();
    let text = ax(&project, &home, &["status"], "");
    assert!(text.contains("last ran here with 2026.1.0"), "{text}");
    let json: serde_json::Value =
        serde_json::from_str(&ax(&project, &home, &["status", "--json"], "")).unwrap();
    assert_eq!(json["initDue"]["lastVersion"], "2026.1.0");
    assert_eq!(json["initDue"]["version"], current.as_str());
    let tool = ax(&project, &home, &["tool", "ax_status", "--args", "{}"], "");
    assert!(tool.contains("`ax init` is due"), "{tool}");
    // Without a terminal `ax` names the commands, asks nothing and runs nothing.
    let welcome = ax(&project, &home, &[], "");
    assert!(welcome.contains("ax init --all"), "{welcome}");
    assert_eq!(std::fs::read_to_string(&stamp).unwrap(), "2026.1.0");

    ax(&project, &home, &["init", ".", "--non-interactive"], "");
    assert_eq!(std::fs::read_to_string(&stamp).unwrap(), current);
    assert!(!ax(&project, &home, &["status"], "").contains("ax init --all"));
}

#[test]
fn the_last_checkpoint_of_an_unfinished_turn_reaches_the_next_preflight() {
    let dir = tempfile::tempdir().unwrap();
    let (home, project) = project(dir.path());
    let begin = ["turn", "begin", "--prompt-stdin", "--json"];
    ax(&project, &home, &begin, "repair the importer retry");
    let checkpoint = ["turn", "checkpoint", "--input-stdin"];
    ax(
        &project,
        &home,
        &checkpoint,
        "first note about the importer",
    );
    ax(
        &project,
        &home,
        &checkpoint,
        "importer retry fails on call c2.\nNext: check the lock. token=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
    );
    let next = ax(
        &project,
        &home,
        &["preflight", "--prompt-stdin"],
        "continue with the importer retry",
    );
    assert!(
        next.contains("importer retry fails on call c2. Next: check the lock."),
        "{next}"
    );
    assert!(!next.contains("first note"), "only the last one: {next}");
    assert!(!next.contains("ghp_abcdef"), "a secret is redacted");
}

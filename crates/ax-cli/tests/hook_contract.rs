//! The hook contract older generated hooks rely on, and the session cleanup
//! that goes with it.

mod common;

use common::ax_command;

fn init(root: &std::path::Path) {
    let out = ax_command()
        .current_dir(root)
        .args(["init"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_hook_turn_begin_with_agent_starts_an_unknown_session() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let id = "copilot-hook-contract-1";
    let begin = ax_command()
        .current_dir(dir.path())
        .args([
            "turn",
            "begin",
            "--session",
            id,
            "--agent",
            "copilot",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        begin.status.success(),
        "{}",
        String::from_utf8_lossy(&begin.stderr)
    );

    // Without --agent a mistyped id is still refused.
    let typo = ax_command()
        .current_dir(dir.path())
        .args(["turn", "begin", "--session", "no-such-session-x", "--json"])
        .output()
        .unwrap();
    assert!(!typo.status.success());

    let finish = ax_command()
        .current_dir(dir.path())
        .args(["turn", "finish", "--session", id, "--json"])
        .output()
        .unwrap();
    assert!(
        finish.status.success(),
        "{}",
        String::from_utf8_lossy(&finish.stderr)
    );

    let delete = ax_command()
        .current_dir(dir.path())
        .args(["sessions", "delete", id])
        .output()
        .unwrap();
    assert!(
        delete.status.success(),
        "{}",
        String::from_utf8_lossy(&delete.stderr)
    );
    let again = ax_command()
        .current_dir(dir.path())
        .args(["sessions", "delete", id])
        .output()
        .unwrap();
    assert!(!again.status.success(), "a deleted session is gone");
}

#[test]
fn a_copilot_hook_payload_records_a_turn() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let payload = serde_json::json!({
        "sessionId": "copilot-chat-42",
        "timestamp": 1_765_000_000_000_i64,
        "cwd": dir.path(),
        "prompt": "Fix the footer"
    });
    let mut child = ax_command()
        .current_dir(dir.path())
        .args(["turn-hook", "start"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());

    let list = ax_command()
        .current_dir(dir.path())
        .args(["sessions", "list", "--json"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&list.stdout);
    assert!(text.contains("copilot-chat-42"), "{text}");
}

#[test]
fn doctor_fix_removes_hook_test_sessions_and_reports_turn_hooks() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let run = |args: &[&str]| {
        let out = ax_command()
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    run(&[
        "session",
        "start",
        "--session",
        "copilot-hooktest",
        "--agent",
        "copilot",
    ]);
    run(&["session", "end", "--session", "copilot-hooktest"]);
    let fixed = run(&["doctor", "--fix"]);
    assert!(
        fixed.contains("deleted the hook test session copilot-hooktest"),
        "{fixed}"
    );
    let report = run(&["doctor", "--json"]);
    assert!(report.contains("turn_hooks"), "{report}");
    assert!(
        !report.contains("Restart the MCP server in Cursor"),
        "{report}"
    );
}

#[test]
fn init_leaves_the_sync_to_a_live_process_that_holds_the_index_lock() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    // This test process plays the ax server that is updating the index.
    let mut lock = ax_utils::file_lock::FileLock::new(&dir.path().join(".ax"));
    lock.acquire().unwrap();
    let started = std::time::Instant::now();
    let out = ax_command()
        .current_dir(dir.path())
        .args(["init"])
        .output()
        .unwrap();
    let elapsed = started.elapsed();
    lock.release().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("init leaves the sync to it"), "{text}");
    assert!(elapsed < std::time::Duration::from_secs(60), "{elapsed:?}");
}

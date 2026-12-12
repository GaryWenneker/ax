//! ax fills the topic notes (`.ax/memory/`) itself at the end of a turn, for
//! every agent whose hook ends it: a directive the user states lands in a note
//! with its session and turn as the source; chit-chat adds nothing.

mod common;

use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use common::ax_command;

fn init(root: &Path) {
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

fn hook(root: &Path, phase: &str, payload: serde_json::Value) {
    let mut child = ax_command()
        .current_dir(root)
        .env("AX_INTEL_MODEL_SUMMARY", "0")
        .args(["turn-hook", phase])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A Claude Code turn: `session_id`, `hook_event_name`.
fn claude_turn(root: &Path, session: &str, prompt: &str) {
    let cwd = root.to_string_lossy();
    hook(
        root,
        "start",
        serde_json::json!({ "session_id": session, "cwd": cwd, "prompt": prompt, "hook_event_name": "UserPromptSubmit" }),
    );
    hook(
        root,
        "end",
        serde_json::json!({ "session_id": session, "cwd": cwd, "hook_event_name": "Stop", "last_assistant_message": "Done." }),
    );
}

/// A GitHub Copilot turn: camelCase `sessionId`, no event name.
fn copilot_turn(root: &Path, session: &str, prompt: &str) {
    let cwd = root.to_string_lossy();
    hook(
        root,
        "start",
        serde_json::json!({ "sessionId": session, "cwd": cwd, "prompt": prompt }),
    );
    hook(
        root,
        "end",
        serde_json::json!({ "sessionId": session, "cwd": cwd }),
    );
}

fn notes(root: &Path) -> String {
    let dir = root.join(".ax/memory");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return String::new();
    };
    let mut all = String::new();
    for e in entries.flatten() {
        if e.file_name() != "MEMORY.md" {
            all.push_str(&std::fs::read_to_string(e.path()).unwrap_or_default());
            all.push('\n');
        }
    }
    all
}

#[test]
fn a_claude_session_decision_lands_in_a_topic_note_with_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root);
    let session = "claude-topic-notes-1";
    claude_turn(
        root,
        session,
        "From now on always store money as integer cents, never as floats.",
    );
    let all = notes(root);
    assert!(all.contains("integer cents"), "{all}");
    assert!(
        all.contains(&format!("(source: session {session} turn ")),
        "{all}"
    );
    let index = std::fs::read_to_string(root.join(".ax/memory/MEMORY.md")).unwrap();
    assert!(index.contains("conventions"), "{index}");
}

#[test]
fn a_copilot_session_decision_lands_in_a_topic_note_with_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root);
    let session = "copilot-topic-notes-1";
    copilot_turn(
        root,
        session,
        "You must always run the database migrations before the seed script.",
    );
    let all = notes(root);
    assert!(all.contains("database migrations"), "{all}");
    assert!(
        all.contains(&format!("(source: session {session} turn ")),
        "{all}"
    );
}

#[test]
fn chit_chat_writes_no_note() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root);
    claude_turn(
        root,
        "claude-topic-notes-chat",
        "Thanks, that looks great! How was your weekend?",
    );
    copilot_turn(
        root,
        "copilot-topic-notes-chat",
        "ok nice, what does this function do?",
    );
    assert!(notes(root).trim().is_empty(), "{}", notes(root));
}

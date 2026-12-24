//! The prompt hook gives a chat the project's history: an agent that never
//! calls preflight itself still learns where work was left.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn ax(dir: &Path, home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ax"));
    cmd.current_dir(dir)
        .env("HOME", home)
        .env("AX_HOME_DIR", home)
        .env("USERPROFILE", home)
        .env("AX_NO_UPDATE_CHECK", "1")
        .env("NO_COLOR", "1");
    cmd
}

fn hook(repo: &Path, home: &Path, session: &str, prompt: &str) -> String {
    let mut child = ax(repo, home)
        .arg("prompt-hook")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ax prompt-hook");
    let payload = serde_json::json!({ "prompt": prompt, "cwd": repo, "session_id": session });
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "exit {:?}", out.status.code());
    String::from_utf8(out.stdout).unwrap()
}

fn turn(session: &str, id: &str, at_ms: u128, request: &str, outcome: &str) -> String {
    serde_json::json!({
        "turnId": id, "sessionId": session, "atMs": at_ms as i64,
        "request": request, "outcome": outcome,
        "summary": format!("Asked: {request} Result: {outcome}"), "source": "hook",
    })
    .to_string()
}

#[test]
fn the_hook_tells_a_new_chat_where_work_was_left_and_finds_earlier_work() {
    let repo = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let (repo, home) = (repo.path(), home.path());
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    let out = ax(repo, home)
        .args(["init", "."])
        .stdin(Stdio::null())
        .output()
        .expect("run ax init");
    assert!(
        repo.join(".ax/ax.db").is_file(),
        "ax init failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let mut lines = Vec::new();
    // Chats that each ask the same test question are no work to pick up.
    for i in 0..6 {
        lines.push(turn(
            &format!("11111111-1111-4111-8111-00000000000{i}"),
            "1",
            now - 9_000 + i,
            "kan ik ax provisionen via homebrew?",
            "Ik verander niets.",
        ));
    }
    let work = "22222222-2222-4222-8222-000000000001";
    lines.push(turn(
        work,
        "1",
        now - 8_000,
        "los de berichten in de zip van de bridge op",
        "De bridge leest de zip en meldt 67 berichten.",
    ));
    lines.push(turn(
        work,
        "2",
        now - 7_000,
        "zet de bridge op main",
        "Alle fixes van de bridge staan op main.",
    ));
    std::fs::create_dir_all(repo.join(".ax/intel")).unwrap();
    std::fs::write(repo.join(".ax/intel/turns.jsonl"), lines.join("\n") + "\n").unwrap();

    let chat = "33333333-3333-4333-8333-000000000001";
    let first = hook(repo, home, chat, "Is alles gedaan van de bridge?");
    assert!(first.contains("name=\"where_you_left_off\""), "{first}");
    assert!(
        first.contains("Alle fixes van de bridge staan op main."),
        "{first}"
    );
    assert!(first.contains("name=\"earlier_work\""), "{first}");
    assert!(
        !first.contains("homebrew"),
        "test runs are left out: {first}"
    );

    // Once per chat.
    let second = hook(repo, home, chat, "Is alles gedaan van de bridge?");
    assert!(!second.contains("where_you_left_off"), "{second}");

    // A reply names nothing: no search result is made up for it.
    let reply = hook(repo, home, chat, "ja");
    assert!(!reply.contains("earlier_work"), "{reply}");
}

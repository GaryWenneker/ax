//! A chat whose context was compacted gets back what ax kept of it: once,
//! from the prompt hook or from preflight, whichever comes first.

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
        .env("NO_COLOR", "1")
        .env_remove("AX_SESSION");
    cmd
}

/// Run `ax <args>` with `payload` on stdin; its stdout.
fn run(repo: &Path, home: &Path, args: &[&str], payload: &str) -> String {
    let mut child = ax(repo, home)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ax");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "ax {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn turn(session: &str, id: &str, at_ms: u128, request: &str, outcome: &str) -> String {
    serde_json::json!({
        "turnId": id, "sessionId": session, "atMs": at_ms as i64,
        "request": request, "outcome": outcome,
        "summary": format!("Asked: {request} Result: {outcome}"), "source": "hook",
    })
    .to_string()
}

/// The `<ax_recovery>` block in what a hook or preflight printed.
fn recovery(out: &str) -> Option<&str> {
    let start = out.find("<ax_recovery ")?;
    let end = out[start..].find("</ax_recovery>")? + "</ax_recovery>".len();
    Some(&out[start..start + end])
}

fn captures(repo: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(repo.join(".ax/ctx-captures.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| v["captures"].as_array().cloned())
        .unwrap_or_default()
}

#[test]
fn a_compacted_chat_gets_its_task_back_once() {
    let repo = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let (repo, home) = (repo.path(), home.path());
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    git(repo, &["init", "-q", "-b", "feature/ledger-import"]);
    git(repo, &["add", "src"]);
    git(repo, &["commit", "-q", "-m", "first"]);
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
    let chat = "44444444-4444-4444-8444-000000000001";
    let other = "55555555-5555-4555-8555-000000000002";
    let lines = [
        turn(
            chat,
            "1",
            now - 9_000,
            "Why does the ledger import skip the last row?",
            "The reader stops one line early: the file has no trailing newline.",
        ),
        turn(
            chat,
            "2",
            now - 8_000,
            "From now on run the import tests before every commit.",
            "Added the step to the checklist.",
        ),
        turn(
            other,
            "1",
            now - 7_000,
            "Rename the settings file",
            "Renamed it to config.toml.",
        ),
    ];
    std::fs::create_dir_all(repo.join(".ax/intel")).unwrap();
    std::fs::write(repo.join(".ax/intel/turns.jsonl"), lines.join("\n") + "\n").unwrap();
    let prompt = |session: &str, text: &str| {
        serde_json::json!({ "prompt": text, "cwd": repo, "session_id": session }).to_string()
    };

    // Before any compaction a prompt gets no recovery block.
    let before = run(
        repo,
        home,
        &["prompt-hook"],
        &prompt(chat, "Add a test for it"),
    );
    assert_eq!(recovery(&before), None, "{before}");

    // A cleared chat starts over on purpose: nothing is noted for it.
    let cleared = serde_json::json!({
        "hook_event_name": "SessionStart", "source": "clear", "session_id": chat, "cwd": repo,
    });
    assert_eq!(run(repo, home, &["context-hook"], &cleared.to_string()), "");
    assert!(captures(repo).is_empty());

    // Claude Code compacts: `PreCompact` first. What it printed would be
    // compacted away, so it prints nothing.
    let compacting = serde_json::json!({
        "hook_event_name": "PreCompact", "trigger": "auto", "session_id": chat, "cwd": repo,
    });
    assert_eq!(
        run(repo, home, &["context-hook"], &compacting.to_string()),
        ""
    );
    let noted = captures(repo);
    assert_eq!(noted.len(), 1, "one compaction, one capture: {noted:?}");
    assert_eq!(noted[0]["session"], chat);
    assert_eq!(noted[0]["feature"], "feature/ledger-import");
    assert_eq!(noted[0]["reason"], "PreCompact:auto");
    assert_eq!(noted[0]["head"].as_str().unwrap().len(), 40);

    // Another chat of the project does not get it.
    let elsewhere = run(
        repo,
        home,
        &["prompt-hook"],
        &prompt(other, "Rename it back"),
    );
    assert_eq!(recovery(&elsewhere), None, "{elsewhere}");

    // Then `SessionStart` with source `compact`. Claude Code adds what this
    // hook prints to the chat, so the block is there before the agent's next
    // step: after an automatic compaction no prompt comes that could carry it.
    let started = serde_json::json!({
        "hook_event_name": "SessionStart", "source": "compact", "session_id": chat, "cwd": repo,
    });
    let out = run(repo, home, &["context-hook"], &started.to_string());
    let block = recovery(&out).unwrap_or_else(|| panic!("no recovery block: {out}"));
    assert_eq!(out.trim(), block, "the hook prints the block and no more");
    assert_eq!(captures(repo).len(), 1, "one compaction, one capture");
    assert!(block.starts_with(&format!(
        "<ax_recovery session=\"{chat}\" reset=\"PreCompact:auto\""
    )));
    assert!(
        block.contains("Why does the ledger import skip the last row?"),
        "{block}"
    );
    assert!(
        block.contains("reported, not verified: The reader stops one line early"),
        "{block}"
    );
    assert!(
        block.contains("Standing instructions the person gave in this chat:"),
        "{block}"
    );
    assert!(
        block.contains("run the import tests before every commit"),
        "{block}"
    );
    assert!(
        block.contains("Feature: branch feature/ledger-import"),
        "{block}"
    );
    assert!(block.contains("it did not move"), "{block}");
    assert!(
        !block.contains("Rename the settings file"),
        "another chat's turn: {block}"
    );
    assert!(block.chars().count() <= 4_000, "{}", block.chars().count());

    // Once: the prompt after it gets none, and neither does the agent's own preflight.
    let again = run(repo, home, &["prompt-hook"], &prompt(chat, "ga door"));
    assert_eq!(recovery(&again), None, "{again}");
    let preflight = ["preflight", "--prompt-stdin", "--session", chat];
    let asked = run(repo, home, &preflight, "ga door");
    assert_eq!(recovery(&asked), None, "{asked}");

    // Copilot CLI compacts the chat later: its payload names no event, and
    // the code moved in between. The agent's own preflight gives the block.
    let copilot = serde_json::json!({ "sessionId": chat, "cwd": repo, "trigger": "manual" });
    assert_eq!(
        run(
            repo,
            home,
            &["context-hook", "preCompact"],
            &copilot.to_string()
        ),
        ""
    );
    assert_eq!(captures(repo)[0]["reason"], "preCompact:manual");
    std::fs::write(repo.join("src/lib.rs"), "pub fn a() {}\npub fn b() {}\n").unwrap();
    git(repo, &["commit", "-q", "-am", "second"]);
    let asked = run(repo, home, &preflight, "ga door");
    let block = recovery(&asked).unwrap_or_else(|| panic!("no recovery block: {asked}"));
    assert!(
        block.contains("HEAD moved since the compaction, from "),
        "{block}"
    );
    assert!(
        block.contains("Why does the ledger import skip the last row?"),
        "{block}"
    );
    let asked = run(repo, home, &preflight, "ga door");
    assert_eq!(recovery(&asked), None, "{asked}");

    // A compaction whose `SessionStart` hook did not run (an agent that has
    // none, a hook that timed out): the chat's next prompt carries the block.
    assert_eq!(
        run(repo, home, &["context-hook"], &compacting.to_string()),
        ""
    );
    let out = run(repo, home, &["prompt-hook"], &prompt(chat, "ga door"));
    let block = recovery(&out).unwrap_or_else(|| panic!("no recovery block: {out}"));
    assert!(
        block.contains("Why does the ledger import skip the last row?"),
        "{block}"
    );
    let again = run(repo, home, &["prompt-hook"], &prompt(chat, "ga door"));
    assert_eq!(recovery(&again), None, "{again}");
}

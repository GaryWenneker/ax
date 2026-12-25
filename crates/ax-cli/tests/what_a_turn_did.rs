//! A project that turned `history.actions` on keeps what a turn did, read
//! from the agent's transcript when the turn ends: the commands with their
//! exit status and the text each edit replaced. Off, nothing is read.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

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
        // The commit is older than the turn the test replays.
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// `ms` since the epoch as an RFC 3339 time in UTC.
fn rfc3339(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // The civil date of a day count (days since 1970-01-01).
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        ms.rem_euclid(1000)
    )
}

/// One line of a Claude Code transcript, `seconds` before now.
fn line(
    kind: &str,
    chat: &str,
    repo: &Path,
    seconds: i64,
    content: Value,
    result: Value,
) -> String {
    let mut v = json!({
        "type": kind, "sessionId": chat, "gitBranch": "feature/ledger-import",
        "timestamp": rfc3339(now_ms() - seconds * 1000),
        "cwd": repo.to_string_lossy(), "message": { "content": content },
    });
    if !result.is_null() {
        v["toolUseResult"] = result;
    }
    v.to_string()
}

fn lines_of(repo: &Path, name: &str) -> Vec<Value> {
    std::fs::read_to_string(repo.join(".ax/intel").join(name))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

#[test]
fn a_turn_s_commands_and_edits_are_kept_only_when_the_project_asks() {
    let repo = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let (repo, home) = (repo.path(), home.path());
    std::fs::create_dir_all(repo.join("src")).unwrap();
    let file = repo.join("src/import.rs");
    std::fs::write(&file, "pub fn import() {\n    let rows = read(path);\n}\n").unwrap();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["add", "src"]);
    git(repo, &["commit", "-q", "-m", "first"]);
    git(repo, &["checkout", "-q", "-b", "feature/ledger-import"]);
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

    let chat = "66666666-6666-4666-8666-000000000001";
    let path = file.to_string_lossy().to_string();
    let transcript = home.join("chat.jsonl");
    let text = [
        line("assistant", chat, repo, 300,
            json!([{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"cargo test -p ledger"}}]), Value::Null),
        line("user", chat, repo, 290,
            json!([{"type":"tool_result","tool_use_id":"toolu_1","is_error":true,
                    "content":"Exit code 101\nerror[E0308]: mismatched types in ledger::import\ntest result: FAILED. 2 passed; 1 failed"}]),
            json!("Error: Exit code 101")),
        line("assistant", chat, repo, 280,
            json!([{"type":"tool_use","id":"toolu_2","name":"Edit","input":{
                "file_path": path, "old_string":"    let rows = read(path);",
                "new_string":"    let rows = read_all_rows(path)?;\n    let total = rows.len() as u64;"}}]), Value::Null),
        line("user", chat, repo, 279,
            json!([{"type":"tool_result","tool_use_id":"toolu_2","content":"The file has been updated."}]),
            json!({"filePath": path})),
        line("assistant", chat, repo, 270,
            json!([{"type":"tool_use","id":"toolu_3","name":"Bash","input":{"command":"cargo test -p ledger"}}]), Value::Null),
        line("user", chat, repo, 260,
            json!([{"type":"tool_result","tool_use_id":"toolu_3","is_error":false,"content":"test result: ok. 3 passed"}]),
            json!({"stdout":"test result: ok. 3 passed","stderr":"","interrupted":false})),
        line("assistant", chat, repo, 250,
            json!([{"type":"tool_use","id":"toolu_4","name":"Bash","input":{"command":"git push --force origin feature/ledger-import"}}]), Value::Null),
        line("user", chat, repo, 249,
            json!([{"type":"tool_result","tool_use_id":"toolu_4","is_error":false,"content":"done"}]),
            json!({"stdout":"done","stderr":"","interrupted":false})),
    ]
    .join("\n");
    std::fs::write(&transcript, text).unwrap();
    let stop = json!({
        "session_id": chat, "cwd": repo.to_string_lossy(), "hook_event_name": "Stop",
        "transcript_path": transcript.to_string_lossy(),
    })
    .to_string();

    // Off unless the project turns it on: the stop hook reads nothing.
    run(repo, home, &["stop-hook"], &stop);
    assert!(lines_of(repo, "commands.jsonl").is_empty());
    assert!(lines_of(repo, "edits.jsonl").is_empty());
    let how = run(repo, home, &["how", "cargo"], "");
    assert!(how.starts_with("No command is kept"), "{how}");

    // `commands` keeps the commands and no edit.
    run(
        repo,
        home,
        &["settings", "set", "history.actions=commands"],
        "",
    );
    run(repo, home, &["stop-hook"], &stop);
    assert_eq!(lines_of(repo, "commands.jsonl").len(), 2);
    assert!(lines_of(repo, "edits.jsonl").is_empty());

    // `edits` keeps the replaced text too; a call read again is kept once.
    run(
        repo,
        home,
        &["settings", "set", "history.actions=edits"],
        "",
    );
    run(repo, home, &["stop-hook"], &stop);
    run(repo, home, &["stop-hook"], &stop);
    let commands = lines_of(repo, "commands.jsonl");
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert_eq!(commands[0]["status"], "failed");
    assert_eq!(commands[0]["exit"], 101);
    assert_eq!(commands[1]["status"], "passed");
    assert!(
        !commands
            .iter()
            .any(|c| c["line"].as_str().unwrap_or("").contains("--force")),
        "a destructive command is never kept: {commands:?}"
    );
    let edits = lines_of(repo, "edits.jsonl");
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0]["path"], "src/import.rs");

    let how = run(repo, home, &["how", "cargo"], "");
    assert!(
        how.contains("`cargo test -p ledger`: 2 run(s), 1 passed, 1 failed"),
        "{how}"
    );
    let none = run(repo, home, &["how", "git"], "");
    assert!(none.contains("No kept command runs `git`"), "{none}");

    let fix = run(repo, home, &["fix", "mismatched", "types"], "");
    assert!(
        fix.contains("`cargo test -p ledger` failed (exit 101)"),
        "{fix}"
    );
    assert!(fix.contains("The same command passed"), "{fix}");

    // `ax restore` shows the replaced text and leaves the file as it is.
    let before = std::fs::read_to_string(&file).unwrap();
    let shown = run(repo, home, &["restore", "src/import.rs"], "");
    assert!(shown.contains("    let rows = read(path);"), "{shown}");
    assert!(shown.contains("after the newest commit"), "{shown}");
    // The whole path, as the system hands out the folder, finds the same edit.
    let whole = run(repo, home, &["restore", &file.to_string_lossy()], "");
    assert!(whole.contains("    let rows = read(path);"), "{whole}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);

    // The feature's handoff names its checks by exit status.
    let now = now_ms();
    let turn = json!({
        "turnId": "1", "sessionId": chat, "atMs": now - 200_000, "branch": "feature/ledger-import",
        "request": "Make the import keep the last row", "outcome": "The tests pass now.",
        "summary": "Asked: make the import keep the last row. Result: the tests pass now.",
        "source": "hook",
    });
    std::fs::write(repo.join(".ax/intel/turns.jsonl"), format!("{turn}\n")).unwrap();
    let feature = run(
        repo,
        home,
        &["intel", "feature", "feature/ledger-import"],
        "",
    );
    assert!(
        feature.contains("Checks, by the exit status of each one's last run"),
        "{feature}"
    );
    assert!(feature.contains("- passed ("), "{feature}");
    assert!(feature.contains("`cargo test -p ledger`"), "{feature}");

    // The chat's agent is told how a check gets a status of its own: when a
    // chat starts, and after a check that left none. Not while its checks can
    // be told apart.
    let prompt = |session: &str, text: &str| {
        json!({ "prompt": text, "cwd": repo, "session_id": session }).to_string()
    };
    let fresh = "77777777-7777-4777-8777-000000000002";
    let first = run(
        repo,
        home,
        &["prompt-hook"],
        &prompt(fresh, "Add the totals"),
    );
    assert!(first.contains("<ax_section name=\"checks\">"), "{first}");
    assert!(first.contains("set -o pipefail"), "{first}");
    let next = run(repo, home, &["prompt-hook"], &prompt(chat, "ga door"));
    assert!(!next.contains("name=\"checks\""), "{next}");
    let piped = [
        line("assistant", chat, repo, 100,
            json!([{"type":"tool_use","id":"toolu_5","name":"Bash","input":{"command":"cargo test -p ledger 2>&1 | tail -5"}}]), Value::Null),
        line("user", chat, repo, 99,
            json!([{"type":"tool_result","tool_use_id":"toolu_5","is_error":false,"content":"test result: ok"}]),
            json!({"stdout":"test result: ok","stderr":"","interrupted":false})),
    ]
    .join("\n");
    let mut longer = std::fs::read_to_string(&transcript).unwrap();
    longer.push('\n');
    longer.push_str(&piped);
    std::fs::write(&transcript, &longer).unwrap();
    run(repo, home, &["stop-hook"], &stop);
    let told = run(repo, home, &["prompt-hook"], &prompt(chat, "ga door"));
    assert!(told.contains("<ax_section name=\"checks\">"), "{told}");
    assert!(
        told.contains("`cargo test -p ledger 2>&1`, left no exit status of its own"),
        "{told}"
    );
    let again = run(repo, home, &["prompt-hook"], &prompt(chat, "ga door"));
    assert!(
        !again.contains("name=\"checks\""),
        "once per check: {again}"
    );
    // After `set -o pipefail` the same check keeps its own failure.
    let strict = [
        line("assistant", chat, repo, 90,
            json!([{"type":"tool_use","id":"toolu_6","name":"Bash","input":{"command":"set -o pipefail; cargo test -p ledger 2>&1 | tail -5"}}]), Value::Null),
        line("user", chat, repo, 89,
            json!([{"type":"tool_result","tool_use_id":"toolu_6","is_error":true,"content":"Exit code 101\ntest result: FAILED"}]),
            json!("Error: Exit code 101")),
    ]
    .join("\n");
    longer.push('\n');
    longer.push_str(&strict);
    std::fs::write(&transcript, &longer).unwrap();
    run(repo, home, &["stop-hook"], &stop);
    let quiet = run(repo, home, &["prompt-hook"], &prompt(chat, "ga door"));
    assert!(!quiet.contains("name=\"checks\""), "{quiet}");
    let feature = run(
        repo,
        home,
        &["intel", "feature", "feature/ledger-import"],
        "",
    );
    assert!(feature.contains("- failed (exit 101"), "{feature}");

    // Switched off again, the handoff stops naming them.
    run(repo, home, &["settings", "set", "history.actions=off"], "");
    let feature = run(
        repo,
        home,
        &["intel", "feature", "feature/ledger-import"],
        "",
    );
    assert!(!feature.contains("Checks, by the exit status"), "{feature}");
}

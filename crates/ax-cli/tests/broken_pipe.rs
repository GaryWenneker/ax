//! A closed stdout ends `ax` quietly: `ax … | head -1` must not print a panic.

#![cfg(unix)]

use std::io::Read;
use std::process::{Command, Stdio};

#[test]
fn a_closed_stdout_ends_ax_without_a_panic() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_ax"))
        // `doctor` prints many lines with `println!`, which panics on a
        // broken pipe unless SIGPIPE has its default action.
        .arg("doctor")
        .current_dir(dir.path())
        .env("HOME", home.path())
        .env("AX_HOME_DIR", home.path())
        .env("USERPROFILE", home.path())
        .env("AX_NO_UPDATE_CHECK", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Close the read end before `ax` writes anything, as `head` does once it
    // has its line.
    drop(child.stdout.take());
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    child.wait().unwrap();
    assert!(
        !stderr.contains("panicked"),
        "ax panicked on a closed stdout:\n{stderr}"
    );
    assert!(
        !stderr.contains("Broken pipe"),
        "ax reported a broken pipe:\n{stderr}"
    );
}

//! Helpers shared by the `ax` integration tests.
//!
//! Each test binary compiles this module on its own and uses only part of it.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();

/// A temporary home directory shared by the tests of one test binary.
///
/// This process already points at it (`HOME`, `AX_HOME_DIR`, the global and
/// usage databases) with telemetry and the update check off, so in-process
/// calls such as `ax_mcp::call_tool` never read or write the developer's
/// `~/.ax`, IDE configs or the network.
pub fn isolated_home() -> &'static Path {
    HOME.get_or_init(new_isolated_home).path()
}

fn new_isolated_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("temporary home");
    for (name, value) in isolation_env(home.path()) {
        std::env::set_var(name, value);
    }
    // Claude Code's own override of `~/.claude` would lead back to the real one;
    // child `ax` processes inherit its removal.
    std::env::remove_var("CLAUDE_CONFIG_DIR");
    home
}

/// Sets the isolated environment before `main`, while the process has one
/// thread. Setting it lazily from a test would race with the other test
/// threads reading the environment (in `getenv` from C code as well).
extern "C" fn isolate_before_main() {
    HOME.get_or_init(new_isolated_home);
}

#[used]
#[cfg_attr(target_vendor = "apple", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(all(unix, not(target_vendor = "apple")), link_section = ".init_array")]
#[cfg_attr(windows, link_section = ".CRT$XCU")]
static ISOLATE_BEFORE_MAIN: extern "C" fn() = isolate_before_main;

/// Variables that keep a child `ax` inside `home` and off the network.
pub fn isolation_env(home: &Path) -> Vec<(&'static str, std::ffi::OsString)> {
    vec![
        ("HOME", home.into()),
        ("AX_HOME_DIR", home.into()),
        ("USERPROFILE", home.into()),
        ("XDG_CONFIG_HOME", home.join(".config").into()),
        ("AX_GLOBAL_DB", home.join("global.db").into()),
        ("AX_USAGE_DB", home.join("usage.db").into()),
        ("AX_TELEMETRY", "0".into()),
        ("AX_NO_UPDATE_CHECK", "1".into()),
        ("AX_NO_WATCHDOG", "1".into()),
        ("AX_NO_IDE_PANEL", "1".into()),
        ("NO_COLOR", "1".into()),
    ]
}

/// Point `cmd` at `home` (see [`isolation_env`]) with stdin closed.
pub fn isolate<'a>(cmd: &'a mut Command, home: &Path) -> &'a mut Command {
    for (name, value) in isolation_env(home) {
        cmd.env(name, value);
    }
    cmd.stdin(Stdio::null())
}

/// `ax` with the shared temporary home of this test binary.
pub fn ax_command() -> Command {
    let mut cmd = Command::new(ax_bin());
    isolate(&mut cmd, isolated_home());
    cmd
}

/// The `ax` binary cargo built for these tests.
pub fn ax_bin() -> PathBuf {
    std::env::var_os("CARGO_BIN_EXE_ax")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let mut p = std::env::current_exe().unwrap();
            p.pop();
            if p.ends_with("deps") {
                p.pop();
            }
            p.join("ax")
        })
}

/// Run `ax` in `root` with `envs` set on that child only, optionally feeding
/// `stdin`. Returns `(exit code, stdout, stderr)`.
pub fn run_ax_env(
    root: &Path,
    args: &[&str],
    stdin: Option<&str>,
    envs: &[(&str, &OsStr)],
) -> (i32, String, String) {
    let mut cmd = Command::new(ax_bin());
    isolate(&mut cmd, isolated_home());
    cmd.current_dir(root).args(args);
    for (name, value) in envs {
        cmd.env(name, value);
    }
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ax");
    if let Some(input) = stdin {
        let mut sin = child.stdin.take().unwrap();
        sin.write_all(input.as_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Run one git command in `root` and fail the test when it does not succeed.
pub fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?} could not start (is git installed?): {e}"));
    assert!(
        out.status.success(),
        "git {args:?} failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Turn `root` into a git repository with one commit of its current files.
pub fn git_init_commit(root: &Path) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "ax@test"]);
    git(root, &["config", "user.name", "ax"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "init"]);
}

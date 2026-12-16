//! `ax mcp remote init` and `ax mcp remote serve` work without `--config` and
//! `--port`: init writes `<project>/.ax/remote-mcp.json`, serve finds it from
//! the project folder (or a subfolder), else `~/.ax/remote-mcp.json`.
//!
//! Every test runs the built `ax` with its own home folder.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};

use common::ax_bin;

fn ax(home: &Path, cwd: &Path) -> Command {
    let mut cmd = Command::new(ax_bin());
    cmd.current_dir(cwd)
        .env("HOME", home)
        .env("AX_HOME_DIR", home)
        .env("USERPROFILE", home)
        .env_remove("AX_GLOBAL_DB")
        .env_remove("AX_USAGE_DB")
        .env("AX_NO_UPDATE_CHECK", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null());
    cmd
}

#[test]
fn serve_without_config_names_where_it_looked_and_how_to_fix_it() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let out = ax(home.path(), work.path())
        .args(["mcp", "remote", "serve"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("No remote MCP configuration found"), "{err}");
    assert!(err.contains("ax mcp remote init"), "{err}");
    assert!(err.contains("--config"), "{err}");
}

#[test]
fn init_without_config_writes_the_project_file_and_suggests_plain_serve() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let init = ax(home.path(), project.path())
        .arg("init")
        .output()
        .unwrap();
    assert!(
        init.status.success(),
        "ax init failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );

    let out = ax(home.path(), project.path())
        .args(["mcp", "remote", "init", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let written = project.path().join(".ax").join("remote-mcp.json");
    assert!(written.is_file(), "{value}");
    assert_eq!(value["serve_from_project"], "ax mcp remote serve");
    assert!(value["local_url"]
        .as_str()
        .unwrap()
        .starts_with("http://127.0.0.1:7081/"));
}

#[test]
fn help_shows_the_defaults() {
    let home = tempfile::tempdir().unwrap();
    let out = ax(home.path(), home.path())
        .args(["mcp", "remote", "serve", "--help"])
        .output()
        .unwrap();
    let help = String::from_utf8_lossy(&out.stdout);
    assert!(help.contains("[default: 7081]"), "{help}");
    assert!(help.contains(".ax/remote-mcp.json"), "{help}");
}

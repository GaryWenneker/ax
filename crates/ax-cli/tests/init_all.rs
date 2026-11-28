//! `ax init` reports the setup steps it could not do, and `ax init --all`
//! fails when a project could not be refreshed.

mod common;

use std::path::Path;
use std::process::{Command, Output};

fn ax(cwd: &Path, home: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(common::ax_bin());
    common::isolate(&mut cmd, home);
    cmd.env("AX_INIT_IDES", "none")
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn init_all_fails_when_a_project_cannot_be_refreshed() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let broken = home.join("work").join("broken");
    std::fs::create_dir_all(broken.join(".ax")).unwrap();
    std::fs::write(broken.join(".ax").join("ax.db"), b"this is not a database").unwrap();
    std::fs::write(broken.join("main.rs"), "fn main() {}\n").unwrap();
    let out = ax(&home, &home, &["init", "--all"]);
    let all = text(&out);
    assert!(!out.status.success(), "{all}");
    assert!(all.contains("1 project(s) failed"), "{all}");
}

#[test]
fn init_reports_a_seed_step_it_could_not_do() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(project.join(".ax")).unwrap();
    std::fs::write(project.join("main.rs"), "fn main() {}\n").unwrap();
    // Files where the policy folders belong: the default policy cannot be seeded.
    std::fs::write(project.join(".ax").join("policy"), b"not a folder").unwrap();
    std::fs::write(project.join(".agents"), b"not a folder").unwrap();
    let out = ax(&project, &home, &["init"]);
    let all = text(&out);
    assert!(
        all.contains("Default policy skipped"),
        "a failed seed step must be reported:\n{all}"
    );
}

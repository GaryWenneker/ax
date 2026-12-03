//! SPEC-06 scenario 3: detection goes through the ax-installer catalog.
//!
//! This binary changes `PATH` and `HOME`, so it holds a single test.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use ax_orchestrator::vendor::{self, Detection, NOT_IN_CATALOG};

fn script(folder: &Path, name: &str, body: &str) {
    let path = folder.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The absolute path of a system tool: PATH holds only the fakes.
fn tool(name: &str) -> String {
    ["/usr/bin", "/bin"]
        .iter()
        .map(|folder| format!("{folder}/{name}"))
        .find(|path| Path::new(path).is_file())
        .unwrap_or_else(|| panic!("{name} is installed"))
}

fn find<'a>(found: &'a [Detection], id: &str) -> &'a Detection {
    found
        .iter()
        .find(|detection| detection.vendor == id)
        .unwrap_or_else(|| panic!("{id} is not in the detection list"))
}

#[test]
fn detection_lists_the_catalog_with_versions_and_names_what_it_lacks() {
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("bin");
    let home = temp.path().join("home");
    let project = temp.path().join("project");
    for folder in [&bin, &home, &project.join(".claude")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    // Only `which` and the fakes are on PATH: no npm, so the npm-root lookup
    // cannot find a real install, and HOME has no ~/.local/bin.
    let which = ["/usr/bin/which", "/bin/which"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .expect("which is installed");
    std::os::unix::fs::symlink(which, bin.join("which")).unwrap();
    script(&bin, "claude", "echo '9.9.9 (Claude Code)'");
    script(&bin, "codex", "echo 'codex-cli 1.2.3'");
    script(&bin, "kiro-cli", "echo 'kiro-cli 0.4.0' >&2; exit 3");
    // An npm global root that holds another Claude Code and a Codex: the
    // catalog looks there first.
    let npm_root = temp.path().join("npm-root");
    for package in ["@anthropic-ai/claude-code", "@openai/codex"] {
        std::fs::create_dir_all(npm_root.join(package)).unwrap();
        std::fs::write(npm_root.join(package).join("cli.js"), "").unwrap();
    }
    script(&bin, "npm", &format!("echo '{}'", npm_root.display()));
    script(&bin, "node", "echo '0.0.1 (npm Claude Code)'");
    // SAFETY of the env change: this test binary has one test.
    unsafe {
        std::env::set_var("PATH", &bin);
        std::env::set_var("HOME", &home);
        std::env::remove_var("NODE");
    }

    let found = vendor::detect_all(&project).unwrap();

    // Claude Code has an adapter: detection reports the program a run starts,
    // the first `claude` on PATH, not the npm install the catalog prefers.
    let claude = find(&found, "claude");
    assert_eq!(
        claude.executable.as_deref(),
        Some(bin.join("claude").as_path())
    );
    assert_eq!(claude.launcher, None);
    assert_eq!(claude.version.as_deref(), Some("9.9.9 (Claude Code)"));
    assert!(claude.in_catalog && claude.configured);
    assert_eq!(claude.version_error, None);

    // Codex is found, but its documentation shows no version command, so no
    // version is guessed.
    // Codex has no adapter: the catalog lookup finds its npm script first,
    // and reports node as the launcher.
    let codex = find(&found, "codex");
    assert_eq!(
        codex.executable.as_deref(),
        Some(npm_root.join("@openai/codex/cli.js").as_path())
    );
    assert_eq!(codex.launcher.as_deref(), Some(bin.join("node").as_path()));
    assert_eq!(codex.version, None);
    assert!(codex
        .note
        .as_deref()
        .unwrap()
        .contains("no documented version command"));

    // A version command that fails: detected, version unknown, the error kept.
    let kiro = find(&found, "kiro");
    assert_eq!(
        kiro.executable.as_deref(),
        Some(bin.join("kiro-cli").as_path())
    );
    assert_eq!(kiro.version.as_deref(), Some("unknown"));
    let error = kiro.version_error.as_deref().unwrap();
    assert!(
        error.contains("failed") && error.contains("kiro-cli 0.4.0"),
        "{error}"
    );

    // Every other catalog CLI is listed as not found.
    for entry in ax_installer::cli_catalog::catalog() {
        let detection = find(&found, entry.id);
        assert!(detection.in_catalog);
        if !["claude", "codex", "kiro"].contains(&entry.id) {
            assert_eq!(detection.executable, None, "{}", entry.id);
            assert_eq!(detection.version, None, "{}", entry.id);
        }
    }

    // A matrix vendor the catalog does not list says so.
    let copilot = find(&found, "copilot");
    assert!(!copilot.in_catalog);
    assert_eq!(copilot.executable, None);
    assert_eq!(copilot.note.as_deref(), Some(NOT_IN_CATALOG));
    let matrix = vendor::matrix().unwrap();
    for entry in matrix["vendors"].as_array().unwrap() {
        find(&found, entry["id"].as_str().unwrap());
    }

    // The JSON keeps the old fields and adds the new ones.
    let json = serde_json::to_value(claude).unwrap();
    for key in ["vendor", "configured", "executable", "version", "inCatalog"] {
        assert!(json.get(key).is_some(), "{key} is missing from {json}");
    }

    // The adapter's own detect and version use the same lookup.
    let adapter = vendor::adapter("claude").unwrap();
    assert_eq!(adapter.detect(&project).unwrap(), claude.clone());
    assert_eq!(adapter.version().unwrap(), "9.9.9 (Claude Code)");

    // Review round 1, finding 1: a CLI that leaves a process holding its
    // output does not hold detection up, and the process is stopped.
    let marker = temp.path().join("leftover-ran");
    script(
        &bin,
        "claude",
        &format!(
            "echo '9.9.9 (Claude Code)'; ({sleep} 3; {touch} '{}') &",
            marker.display(),
            sleep = tool("sleep"),
            touch = tool("touch")
        ),
    );
    let started = std::time::Instant::now();
    let found = vendor::detect_cli("claude");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(found.version.as_deref(), Some("9.9.9 (Claude Code)"));
    std::thread::sleep(std::time::Duration::from_secs(4));
    assert!(!marker.exists(), "the leftover process was not stopped");

    // A version command that never ends is stopped at the limit.
    script(&bin, "kiro-cli", &format!("{} 60", tool("sleep")));
    let started = std::time::Instant::now();
    let kiro = vendor::detect_cli("kiro");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(15),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(kiro.version.as_deref(), Some("unknown"));
    assert!(
        kiro.version_error
            .as_deref()
            .unwrap()
            .contains("did not finish"),
        "{kiro:?}"
    );

    // Review round 2, finding 2: a version command runs in its own process
    // group, so Ctrl-C at the terminal does not reach it. The CLI and the
    // server stop it, and what it started, with `stop_version_checks`.
    let late = temp.path().join("late-marker");
    script(
        &bin,
        "kiro-cli",
        &format!(
            "({} 3; {} '{}') & {} 60",
            tool("sleep"),
            tool("touch"),
            late.display(),
            tool("sleep")
        ),
    );
    let checking = std::thread::spawn(|| vendor::detect_cli("kiro"));
    std::thread::sleep(std::time::Duration::from_secs(1));
    assert_eq!(vendor::stop_version_checks(), 1, "one check is running");
    let started = std::time::Instant::now();
    let kiro = checking.join().unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(kiro.version.as_deref(), Some("unknown"), "{kiro:?}");
    assert_eq!(
        vendor::stop_version_checks(),
        0,
        "nothing is left registered"
    );
    std::thread::sleep(std::time::Duration::from_secs(4));
    assert!(!late.exists(), "the stopped check's child still ran");

    // Review round 3, finding 2: the stop is a cancel. A version command
    // that detection would start after it is not started at all.
    let started_marker = temp.path().join("started-after-stop");
    script(
        &bin,
        "kiro-cli",
        &format!(
            "{} '{}'; echo 'kiro-cli 0.5.0'",
            tool("touch"),
            started_marker.display()
        ),
    );
    let kiro = vendor::detect_cli("kiro");
    assert_eq!(kiro.version.as_deref(), Some("unknown"), "{kiro:?}");
    assert!(
        kiro.version_error
            .as_deref()
            .is_some_and(|error| error.contains("stopped")),
        "{kiro:?}"
    );
    assert!(
        !started_marker.exists(),
        "a version command started after the stop"
    );
}

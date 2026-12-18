//! `ax init` seeding flags, `ax configure`, `ax skills` and `ax rules`, run as
//! the binary without a terminal. Temp HOME, so no real config is touched.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Project {
    _dir: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
}

fn ax(p: &Project, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ax"))
        .args(args)
        .current_dir(&p.root)
        .env("HOME", &p.home)
        .env("AX_HOME_DIR", &p.home)
        .env("USERPROFILE", &p.home)
        .env("XDG_CONFIG_HOME", p.home.join(".config"))
        .env("AX_GLOBAL_DB", p.home.join("global.db"))
        .env("AX_TELEMETRY", "0")
        .env("AX_NO_UPDATE_CHECK", "1")
        .env("AX_NO_WATCHDOG", "1")
        .env("AX_NO_IDE_PANEL", "1")
        .env("AX_INIT_IDES", "none")
        .stdin(Stdio::null())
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

fn ok(p: &Project, args: &[&str]) -> Output {
    let out = ax(p, args);
    assert!(out.status.success(), "ax {args:?}:\n{}", text(&out));
    out
}

fn json(p: &Project, args: &[&str]) -> Value {
    serde_json::from_slice(&ok(p, args).stdout).unwrap()
}

/// A project directory after `ax init` with `init_args`.
fn init(init_args: &[&str]) -> Project {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let root = dir.path().join("proj");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    let p = Project {
        _dir: dir,
        home,
        root,
    };
    let mut args = vec!["init"];
    args.extend_from_slice(init_args);
    ok(&p, &args);
    p
}

fn files_under(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| {
            let path = e.path();
            if path.is_dir() {
                files_under(&path)
            } else {
                1
            }
        })
        .sum()
}

fn enabled(p: &Project) -> Vec<String> {
    let list = json(p, &["skills", "list", "--json", "--enabled"]);
    let rules = json(p, &["rules", "list", "--json", "--enabled"]);
    let mut keys: Vec<String> = [list, rules]
        .iter()
        .flat_map(|v| v["items"].as_array().cloned().unwrap_or_default())
        .map(|i| i["key"].as_str().unwrap().to_string())
        .collect();
    keys.sort();
    keys
}

#[test]
fn init_without_a_terminal_is_clean_and_writes_no_optional_file() {
    let p = init(&[]);
    assert_eq!(files_under(&p.root.join(".agents")), 0);
    let list = json(&p, &["skills", "list", "--json"]);
    assert_eq!(list["profile"], "clean");
    assert_eq!(list["counts"]["rulesEnabled"], 0);
    assert_eq!(list["counts"]["skillsEnabled"], 0);
    assert!(list["counts"]["rulesTotal"].as_u64().unwrap() > 0);
}

#[test]
fn init_profile_and_select_choose_up_front_and_a_second_init_keeps_it() {
    let p = init(&["--profile", "recommended", "--select", "kubernetes-safety"]);
    let first = enabled(&p);
    assert!(first.contains(&"skill:startup".to_string()), "{first:?}");
    assert!(
        first.contains(&"rule:kubernetes-safety".to_string()),
        "{first:?}"
    );
    assert!(p.root.join(".agents/rules/kubernetes-safety.mdc").is_file());

    ok(&p, &["init", "--non-interactive"]);
    assert_eq!(enabled(&p), first, "a re-init keeps the selection");
}

#[test]
fn configure_dry_run_changes_nothing_and_yes_applies() {
    let p = init(&["--clean"]);
    let plan = json(
        &p,
        &["configure", "--profile", "full", "--dry-run", "--json"],
    );
    assert_eq!(plan["applied"], false);
    assert!(!plan["plan"]["activate"].as_array().unwrap().is_empty());
    assert_eq!(
        files_under(&p.root.join(".agents")),
        0,
        "dry run writes nothing"
    );

    ok(&p, &["configure", "--enable", "tdd,utf8-no-bom", "--yes"]);
    assert_eq!(enabled(&p), ["rule:utf8-no-bom", "skill:tdd"]);
    ok(&p, &["configure", "--disable", "tdd", "--yes"]);
    assert_eq!(enabled(&p), ["rule:utf8-no-bom"]);
}

#[test]
fn skills_and_rules_enable_disable_and_all() {
    let p = init(&["--clean"]);
    ok(&p, &["skills", "enable", "tdd", "systematic-debugging"]);
    assert!(p.root.join(".agents/skills/tdd/SKILL.md").is_file());
    ok(&p, &["skills", "disable", "tdd"]);
    assert!(!p.root.join(".agents/skills/tdd").exists());
    assert_eq!(enabled(&p), ["skill:systematic-debugging"]);

    ok(&p, &["rules", "enable", "--all"]);
    let rules = json(&p, &["rules", "list", "--json"]);
    assert_eq!(
        rules["counts"]["rulesEnabled"],
        rules["counts"]["rulesTotal"]
    );
    assert_eq!(
        rules["counts"]["skillsEnabled"], 1,
        "--all on rules leaves skills alone"
    );
    ok(&p, &["rules", "disable", "--all"]);
    assert_eq!(enabled(&p), ["skill:systematic-debugging"]);

    // A rule id is refused by `ax skills`, and an unknown id changes nothing.
    assert!(!ax(&p, &["skills", "enable", "utf8-no-bom"])
        .status
        .success());
    assert!(!ax(&p, &["rules", "enable", "not-bundled"]).status.success());
    assert_eq!(enabled(&p), ["skill:systematic-debugging"]);
}

#[test]
fn a_modified_rule_is_kept_when_disabled_and_comes_back_unchanged() {
    let p = init(&["--clean"]);
    ok(&p, &["rules", "enable", "utf8-no-bom"]);
    let rule = p.root.join(".agents/rules/utf8-no-bom.mdc");
    let mine = format!(
        "{}\nMy own extra line.\n",
        std::fs::read_to_string(&rule).unwrap()
    );
    std::fs::write(&rule, &mine).unwrap();

    ok(&p, &["rules", "disable", "utf8-no-bom"]);
    assert!(!rule.exists());
    let kept = p.root.join(".ax/policy-inactive/rules/utf8-no-bom.mdc");
    assert!(std::fs::read_to_string(&kept)
        .unwrap()
        .contains("My own extra line."));

    ok(&p, &["rules", "enable", "utf8-no-bom"]);
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), mine);
}

#[test]
fn export_then_import_into_another_project() {
    let a = init(&["--profile", "recommended"]);
    let file = a.root.join("selection.json");
    ok(&a, &["configure", "--export", file.to_str().unwrap()]);

    let b = init(&["--clean"]);
    let preview = json(
        &b,
        &[
            "configure",
            "--import",
            file.to_str().unwrap(),
            "--dry-run",
            "--json",
        ],
    );
    assert_eq!(preview["applied"], false);
    assert!(enabled(&b).is_empty());
    ok(
        &b,
        &["configure", "--import", file.to_str().unwrap(), "--yes"],
    );
    assert_eq!(enabled(&b), enabled(&a));
}

#[test]
fn a_dependency_is_refused_without_with_deps_on_the_machine() {
    let p = init(&["--clean"]);
    let refused = ax(&p, &["rules", "enable", "old-coder-mandatory", "--machine"]);
    assert!(!refused.status.success(), "{}", text(&refused));
    assert!(text(&refused).contains("old-coder"), "{}", text(&refused));
    ok(
        &p,
        &[
            "rules",
            "enable",
            "old-coder-mandatory",
            "--machine",
            "--with-deps",
        ],
    );
    let machine = json(&p, &["skills", "list", "--json", "--machine", "--enabled"]);
    assert!(
        machine["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["key"] == "skill:old-coder"),
        "{machine}"
    );
}

fn saved_mode(p: &Project) -> Option<String> {
    let text = std::fs::read_to_string(p.root.join("ax.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v["agents"]["mode"].as_str().map(str::to_string)
}

fn machine_rule(p: &Project, id: &str) -> bool {
    p.home
        .join(".ax/global_policy/rules")
        .join(format!("{id}.mdc"))
        .is_file()
}

#[test]
fn init_installs_only_what_mcp_needs_and_no_machine_rule() {
    let p = init(&[]);
    assert_eq!(saved_mode(&p).as_deref(), Some("mcp"));
    assert_eq!(files_under(&p.root.join(".agents")), 0);
    assert!(
        !machine_rule(&p, "policy-lives-in-ax"),
        "a machine rule was written without being chosen"
    );
    assert_eq!(files_under(&p.home.join(".ax/global_policy/skills")), 0);
}

#[test]
fn init_mode_cli_is_saved_and_kept_by_a_second_init() {
    let p = init(&["--mode", "cli"]);
    assert_eq!(saved_mode(&p).as_deref(), Some("cli"));
    ok(&p, &["init", "--non-interactive"]);
    assert_eq!(
        saved_mode(&p).as_deref(),
        Some("cli"),
        "a re-init keeps the mode"
    );
    ok(&p, &["init", "--non-interactive", "--mode", "mcp"]);
    assert_eq!(saved_mode(&p).as_deref(), Some("mcp"));
}

#[test]
fn init_with_policy_installs_rules_and_skills_only_when_asked() {
    let p = init(&["--with", "policy"]);
    let on = enabled(&p);
    assert!(on.contains(&"skill:startup".to_string()), "{on:?}");
    assert!(files_under(&p.root.join(".agents")) > 0);
    assert!(machine_rule(&p, "policy-lives-in-ax"));
}

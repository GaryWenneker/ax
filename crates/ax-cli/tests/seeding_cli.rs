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

/// Opt this machine in to `internal` components
/// (`~/.ax/config.json` → `instructions.audience`), keeping its other keys.
fn opt_in_to_internal(home: &Path) {
    let path = home.join(".ax").join("config.json");
    let mut config: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    config["instructions"] = serde_json::json!({"audience": ["customer", "internal"]});
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, config.to_string()).unwrap();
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

fn agents(p: &Project) -> Value {
    let text = std::fs::read_to_string(p.root.join("ax.json")).unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["agents"].clone()
}

/// The status code of a command error that carries `ErrorCode::Invalid`.
const INVALID: i32 = 9;

#[test]
fn the_policy_list_of_integrations_is_the_installer_target_list() {
    assert_eq!(
        ax_policy::config::KNOWN_INTEGRATIONS,
        ax_installer::TARGETS,
        "ax-policy cannot depend on the installer; keep the two lists equal"
    );
}

#[test]
fn init_records_the_integrations_and_the_mode() {
    // AX_INIT_IDES=none answers the IDE question: an empty, recorded list.
    let p = init(&["--clean"]);
    let saved = agents(&p);
    assert_eq!(saved["ides"], serde_json::json!([]), "{saved}");
    assert_eq!(saved["mode"], "mcp");

    ok(&p, &["init", "--non-interactive", "--mode", "cli-only"]);
    assert_eq!(agents(&p)["mode"], "cli-only");
    // A later init without --mode keeps the recorded mode.
    ok(&p, &["init", "--non-interactive"]);
    assert_eq!(agents(&p)["mode"], "cli-only");

    let bad = ax(&p, &["init", "--non-interactive", "--mode", "telepathy"]);
    assert_eq!(bad.status.code(), Some(INVALID), "{}", text(&bad));
}

#[test]
fn configure_changes_integrations_and_mode_and_refuses_unknown_values() {
    let p = init(&["--clean"]);
    let shown = json(
        &p,
        &[
            "configure",
            "--integrations",
            "claude,Codex",
            "--mode",
            "cli-only",
            "--json",
        ],
    );
    assert_eq!(shown["applied"], true, "{shown}");
    let saved = agents(&p);
    assert_eq!(saved["ides"], serde_json::json!(["claude", "codex"]));
    assert_eq!(saved["mode"], "cli-only");
    assert!(enabled(&p).is_empty(), "skills and rules are left alone");

    let unknown = ax(&p, &["configure", "--integrations", "claude,notepad"]);
    assert_eq!(unknown.status.code(), Some(INVALID), "{}", text(&unknown));
    assert!(text(&unknown).contains("notepad"), "{}", text(&unknown));
    let mode = ax(&p, &["configure", "--mode", "rest"]);
    assert_eq!(mode.status.code(), Some(INVALID), "{}", text(&mode));
    assert_eq!(agents(&p), saved, "a refused change writes nothing");

    ok(
        &p,
        &["configure", "--integrations", "none", "--mode", "mcp"],
    );
    let cleared = agents(&p);
    assert_eq!(cleared["ides"], serde_json::json!([]));
    assert_eq!(cleared["mode"], "mcp");
}

#[test]
fn groups_are_toggled_at_init_and_later() {
    let p = init(&["--enable-group", "testing"]);
    assert_eq!(enabled(&p), ["skill:tdd"]);
    assert!(p.root.join(".agents/skills/tdd/SKILL.md").is_file());

    ok(
        &p,
        &[
            "configure",
            "--enable-group",
            "debugging",
            "--disable-group",
            "testing",
            "--yes",
        ],
    );
    assert_eq!(enabled(&p), ["skill:systematic-debugging"]);
    assert!(!p.root.join(".agents/skills/tdd").exists());

    // An existing project keeps what it has when init only names a group.
    ok(
        &p,
        &["init", "--non-interactive", "--enable-group", "conventions"],
    );
    let now = enabled(&p);
    assert!(now.contains(&"skill:systematic-debugging".to_string()));
    assert!(now.contains(&"rule:utf8-no-bom".to_string()), "{now:?}");

    let list = json(&p, &["configure", "--json"]);
    assert!(
        list["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["name"] == "testing"),
        "{list}"
    );
    let unknown = ax(&p, &["configure", "--enable-group", "nope", "--yes"]);
    assert_eq!(unknown.status.code(), Some(INVALID), "{}", text(&unknown));
}

#[test]
fn clean_leaves_only_the_essential_bootstrap() {
    let p = init(&["--profile", "full"]);
    assert!(files_under(&p.root.join(".agents")) > 0);
    ok(&p, &["configure", "--profile", "clean", "--yes"]);
    assert_eq!(files_under(&p.root.join(".agents/rules")), 0);
    assert_eq!(files_under(&p.root.join(".agents/skills")), 0);
    // The IDE bootstrap (AGENTS.md is essential for every integration) is not
    // a catalog item and stays.
    let agents_md = std::fs::read_to_string(p.root.join("AGENTS.md")).unwrap();
    assert!(agents_md.contains("ax_preflight"), "{agents_md}");
}

#[test]
fn a_dependency_is_refused_without_with_deps_on_the_machine() {
    let p = init(&["--clean"]);
    // Since P03-R03 `old-coder-mandatory` is `audience: internal` (ADR-010):
    // a machine that did not opt in does not see it at all.
    let hidden = ax(&p, &["rules", "enable", "old-coder-mandatory", "--machine"]);
    assert!(!hidden.status.success(), "{}", text(&hidden));
    assert!(
        text(&hidden).contains("no bundled machine rule or skill"),
        "{}",
        text(&hidden)
    );
    opt_in_to_internal(&p.home);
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

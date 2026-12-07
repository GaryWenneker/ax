//! P05-R05 (step H): the selective seeding scenarios end to end, run as the
//! `ax` binary without a terminal.
//!
//! Every project gets its own temporary home: `common::isolate` points
//! `HOME`, `AX_HOME_DIR`, the global and usage databases and the config
//! folder there, so the developer's `~/.ax/config.json` (Learned Memory,
//! audiences) and IDE configs never leak in. `AX_INIT_IDES` is removed from
//! the inherited environment and set only where a scenario answers the IDE
//! question.
//!
//! Scenarios: selective init, a clean install, group toggles at init and
//! later, deselection, the mode switch, reseed idempotence, Learned Memory
//! on and off, an integration that is not selected, a project from before
//! P05, `ax doctor`, `ax uninit` and `ax instructions --integration`. The
//! CRLF scenario is a library test (`ax-policy/tests/p05_seeding_scenarios.rs`).

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ax_policy::config::Mode;
use ax_policy::instructions::managed::{self, AX_CLI_MARKERS, AX_MARKERS};
use ax_policy::instructions::reference::vendors::{self, SurfaceKind};
use ax_policy::instructions::sections::LEARNED_MEMORY_HEADING;
use serde_json::Value;

/// `ax` exit status for an invalid argument.
const INVALID: i32 = 9;

struct Project {
    _dir: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
}

impl Project {
    /// A temporary project (one source file) with its own temporary home.
    fn new() -> Project {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let root = dir.path().join("proj");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
        Project {
            _dir: dir,
            home,
            root,
        }
    }

    /// Run `ax args` in the project; `ides` answers the IDE question of
    /// `ax init` (`AX_INIT_IDES`), `None` leaves it unanswered.
    fn run(&self, args: &[&str], ides: Option<&str>) -> Output {
        let mut cmd = Command::new(common::ax_bin());
        common::isolate(&mut cmd, &self.home);
        cmd.current_dir(&self.root)
            .args(args)
            .env_remove("AX_INIT_IDES");
        if let Some(answer) = ides {
            cmd.env("AX_INIT_IDES", answer);
        }
        cmd.output().expect("spawn ax")
    }

    /// [`Project::run`], which must succeed.
    fn ok(&self, args: &[&str], ides: Option<&str>) -> Output {
        let out = self.run(args, ides);
        assert!(out.status.success(), "ax {args:?}:\n{}", text(&out));
        out
    }

    /// `ax init` answering the IDE question with `ides`.
    fn init(&self, ides: &str, extra: &[&str]) -> Output {
        let mut args = vec!["init"];
        args.extend_from_slice(extra);
        self.ok(&args, Some(ides))
    }

    /// Reseed the instruction surfaces: `ax policy sync --fix`.
    fn reseed(&self) -> Output {
        self.ok(&["policy", "sync", "--fix"], None)
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn exists(&self, rel: &str) -> bool {
        std::fs::symlink_metadata(self.path(rel)).is_ok()
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.path(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    /// `agents` of the project `ax.json`, or null.
    fn agents(&self) -> Value {
        std::fs::read_to_string(self.path("ax.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.get("agents").cloned())
            .unwrap_or(Value::Null)
    }

    /// Every project file outside `.ax/` and `.git/`, with its bytes.
    fn snapshot(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        collect(&self.root, &self.root, &mut out);
        out
    }

    /// The MCP-mode instruction surfaces that exist, with their bytes.
    fn surfaces(&self) -> BTreeMap<String, Vec<u8>> {
        mcp_surfaces()
            .into_iter()
            .chain(std::iter::once("AGENTS.md"))
            .filter(|rel| self.path(rel).is_file())
            .map(|rel| (rel.to_string(), std::fs::read(self.path(rel)).unwrap()))
            .collect()
    }

    /// The enabled skill and rule keys, sorted.
    fn enabled(&self) -> Vec<String> {
        let mut keys = Vec::new();
        for kind in ["skills", "rules"] {
            let out = self.ok(&[kind, "list", "--json", "--enabled"], None);
            let list: Value = serde_json::from_slice(&out.stdout).unwrap();
            keys.extend(
                list["items"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|i| i["key"].as_str().map(str::to_string)),
            );
        }
        keys.sort();
        keys
    }
}

fn collect(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap().to_path_buf();
        if rel == Path::new(".ax") || rel == Path::new(".git") {
            continue;
        }
        if path.is_dir() {
            collect(root, &path, out);
        } else if let Ok(bytes) = std::fs::read(path) {
            out.insert(rel, bytes);
        }
    }
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The MCP-mode surfaces that belong to an integration (everything in the
/// vendor table but the `AGENTS.md` baseline), in table order.
fn mcp_surfaces() -> Vec<&'static str> {
    vendors::SURFACES
        .iter()
        .filter(|s| s.mode == Mode::Mcp && !s.baseline())
        .map(|s| s.path)
        .collect()
}

/// The MCP-mode surfaces `ides` select. `.clinerules/ax.md` is left out:
/// it is the variant for a `.clinerules` folder, which these projects do
/// not have.
fn selected_surfaces(ides: &[&str]) -> Vec<&'static str> {
    let ides: Vec<String> = ides.iter().map(|id| id.to_string()).collect();
    vendors::SURFACES
        .iter()
        .filter(|s| s.mode == Mode::Mcp && !s.baseline() && s.selected_by(&ides))
        .map(|s| s.path)
        .filter(|path| *path != ".clinerules/ax.md")
        .collect()
}

/// Assert that exactly the surfaces of `ides` exist besides `AGENTS.md`,
/// which carries the MCP-mode block.
fn assert_only_surfaces_of(p: &Project, ides: &[&str], context: &str) {
    let selected = selected_surfaces(ides);
    assert!(
        p.read("AGENTS.md").contains(AX_MARKERS.start),
        "AGENTS.md has no ax block ({context})"
    );
    for rel in mcp_surfaces() {
        if selected.contains(&rel) {
            assert!(p.exists(rel), "{rel} missing for {ides:?} ({context})");
        } else {
            assert!(!p.exists(rel), "{rel} written for {ides:?} ({context})");
        }
    }
}

/// A block an earlier ax wrote, unmodified, with an older text.
fn older_block() -> String {
    managed::stamped_block(
        "<!-- AX_START -->\n## ax\n\nAn older text ax wrote.\n<!-- AX_END -->",
        &AX_MARKERS,
    )
}

/// Switch the learned memory provider on or off in the machine
/// configuration of `home` (`~/.ax/config.json` → `memoryProviders`),
/// keeping its other keys.
fn set_learned(home: &Path, on: bool) {
    let path = home.join(".ax").join("config.json");
    let mut config: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    config["memoryProviders"] = serde_json::json!({
        "schemaVersion": 1,
        "enabled": true,
        "providers": { "learned": on },
    });
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, config.to_string()).unwrap();
}

// ---------------------------------------------------------------------------
// Selective init and a clean install

#[test]
fn selective_init_writes_only_the_chosen_integrations_surfaces() {
    let p = Project::new();
    p.init("cursor gemini", &[]);
    assert_eq!(p.agents()["ides"], serde_json::json!(["cursor", "gemini"]));
    assert_eq!(p.agents()["mode"], "mcp");
    // The first init already writes them (the integrations are recorded
    // before the IDE seed runs).
    assert_only_surfaces_of(&p, &["cursor", "gemini"], "first init");
    assert!(p.read("GEMINI.md").contains(AX_MARKERS.start));
    assert!(p.read(".cursor/rules/ax.mdc").contains("ax_preflight"));
    // No CLI-only family in MCP mode.
    assert!(!p.read("AGENTS.md").contains(AX_CLI_MARKERS.start));
    assert!(!p.exists(".agents/skills/ax-cli/SKILL.md"));
}

#[test]
fn init_without_an_answer_records_nothing_and_writes_agents_md_only() {
    let p = Project::new();
    p.ok(&["init"], None);
    assert!(p.agents().get("ides").is_none(), "{}", p.agents());
    assert!(p.read("AGENTS.md").contains(AX_MARKERS.start));
    // Without a recorded selection no vendor instruction file is created.
    // (The MCP config JSON is left out: connecting an IDE found on this
    // machine is the installer's, not the seed's.)
    for s in vendors::SURFACES
        .iter()
        .filter(|s| s.mode == Mode::Mcp && !s.baseline() && s.kind != SurfaceKind::Json)
    {
        assert!(!p.exists(s.path), "{} written without a selection", s.path);
    }
}

#[test]
fn a_clean_install_has_the_essential_bootstrap_and_no_optional_items() {
    let p = Project::new();
    p.init("claude", &["--clean"]);
    assert_only_surfaces_of(&p, &["claude"], "clean install");
    assert!(p.read(".claude/CLAUDE.md").contains(AX_MARKERS.start));
    assert!(p.read(".claude/rules/ax.md").contains("ax_preflight"));
    assert!(p.enabled().is_empty(), "{:?}", p.enabled());
    let optional: Vec<PathBuf> = p
        .snapshot()
        .into_keys()
        .filter(|rel| rel.starts_with(".agents"))
        .collect();
    assert!(optional.is_empty(), "optional files: {optional:?}");
}

// ---------------------------------------------------------------------------
// Groups

#[test]
fn groups_toggle_at_init_and_later_and_the_bootstrap_stays() {
    let p = Project::new();
    p.init("cursor", &["--enable-group", "testing"]);
    assert_eq!(p.enabled(), ["skill:tdd"]);
    assert!(p.exists(".agents/skills/tdd/SKILL.md"));

    p.ok(
        &[
            "configure",
            "--enable-group",
            "debugging",
            "--disable-group",
            "testing",
            "--yes",
        ],
        None,
    );
    assert_eq!(p.enabled(), ["skill:systematic-debugging"]);
    assert!(!p.exists(".agents/skills/tdd"));

    p.ok(
        &["configure", "--disable-group", "debugging", "--yes"],
        None,
    );
    assert!(p.enabled().is_empty(), "{:?}", p.enabled());
    // Essential instructions are not a group: they stay with the integration.
    assert_only_surfaces_of(&p, &["cursor"], "after group toggles");
    assert!(p.read(".cursor/rules/ax.mdc").contains("ax_preflight"));

    let unknown = p.run(&["configure", "--enable-group", "nope", "--yes"], None);
    assert_eq!(unknown.status.code(), Some(INVALID), "{}", text(&unknown));
}

// ---------------------------------------------------------------------------
// Deselection, a disabled integration and the mode switch

#[test]
fn deselection_removes_unmodified_ax_content_and_keeps_edits() {
    let p = Project::new();
    p.init("cursor claude", &[]);
    assert_only_surfaces_of(&p, &["cursor", "claude"], "init");

    // The user edits the Cursor rule file and writes their own text around
    // the CLAUDE.md block.
    let edited_rule = format!(
        "{}\nOur own Cursor rule line.\n",
        p.read(".cursor/rules/ax.mdc")
    );
    p.write(".cursor/rules/ax.mdc", &edited_rule);
    let claude = format!(
        "# Team notes\n\nOur own line.\n\n{}",
        p.read(".claude/CLAUDE.md")
    );
    p.write(".claude/CLAUDE.md", &claude);

    let out = p.ok(&["configure", "--integrations", "none"], None);
    assert!(text(&out).contains("Integrations: none"), "{}", text(&out));
    assert_eq!(p.agents()["ides"], serde_json::json!([]));
    let out = p.reseed();

    // Unmodified ax content is gone.
    assert!(
        !p.exists(".cursor/rules/mcp-callmcp-shape.mdc"),
        "{}",
        text(&out)
    );
    assert!(!p.exists(".claude/rules/ax.md"), "{}", text(&out));
    // The edited whole file is kept byte for byte.
    assert_eq!(p.read(".cursor/rules/ax.mdc"), edited_rule);
    // The user's text outside the block stays; the block goes.
    let claude_after = p.read(".claude/CLAUDE.md");
    assert!(claude_after.contains("# Team notes"), "{claude_after}");
    assert!(claude_after.contains("Our own line."), "{claude_after}");
    assert!(!claude_after.contains(AX_MARKERS.start), "{claude_after}");
    // The baseline stays.
    assert!(p.read("AGENTS.md").contains(AX_MARKERS.start));
}

#[test]
fn an_integration_that_is_not_selected_gets_nothing_new() {
    let p = Project::new();
    p.init("cursor", &[]);
    // The user's own files for other tools are there; ax adds nothing.
    p.write(".claude/settings.json", "{}\n");
    p.write(".github/workflows/ci.yml", "on: push\n");
    p.write(".continue/config.yaml", "name: ours\n");
    let before = p.snapshot();
    p.reseed();
    p.ok(&["policy", "sync"], None);
    assert_only_surfaces_of(&p, &["cursor"], "reseed");
    assert_eq!(p.snapshot(), before, "a reseed changed or added a file");
}

#[test]
fn switching_to_cli_only_leaves_only_the_cli_family_and_keeps_an_edited_block() {
    let p = Project::new();
    p.init("claude", &[]);
    assert!(p.read("AGENTS.md").contains(AX_MARKERS.start));
    let edited = p.read(".claude/CLAUDE.md").replacen(
        AX_MARKERS.end,
        &format!("Our own line inside the block.\n{}", AX_MARKERS.end),
        1,
    );
    p.write(".claude/CLAUDE.md", &edited);

    p.init("claude", &["--mode", "cli-only"]);
    assert_eq!(p.agents()["mode"], "cli-only");

    let agents = p.read("AGENTS.md");
    assert!(agents.contains(AX_CLI_MARKERS.start), "{agents}");
    assert!(!agents.contains(AX_MARKERS.start), "{agents}");
    assert!(!p.exists(".claude/rules/ax.md"), "the MCP rule file stayed");
    assert!(p.exists(".claude/rules/ax-cli.md"));
    assert!(p.exists(".agents/skills/ax-cli/SKILL.md"));
    // The edited MCP block is kept and the CLI block sits next to it.
    let claude = p.read(".claude/CLAUDE.md");
    assert!(
        claude.contains("Our own line inside the block."),
        "{claude}"
    );
    assert!(claude.contains(AX_CLI_MARKERS.start), "{claude}");
    // No other MCP-mode surface carries an ax block.
    for rel in mcp_surfaces() {
        if rel == ".claude/CLAUDE.md" || !p.path(rel).is_file() {
            continue;
        }
        assert!(!p.read(rel).contains(AX_MARKERS.start), "{rel}");
    }
    // The project's MCP entry for ax is withdrawn.
    if p.exists(".mcp.json") {
        let mcp: Value = serde_json::from_str(&p.read(".mcp.json")).unwrap();
        assert!(mcp["mcpServers"].get("ax").is_none(), "{mcp}");
    }

    // A reseed in cli-only mode writes no MCP-mode surface back.
    let before = p.snapshot();
    p.reseed();
    assert_eq!(p.snapshot(), before, "a cli-only reseed changed a file");
}

/// No MCP-mode surface carries ax content: the ax-owned MCP files are
/// absent, no shared file has the MCP block, and `.mcp.json` has no ax
/// entry.
fn assert_no_mcp_surfaces(p: &Project, context: &str) {
    for rel in mcp_surfaces() {
        if !p.path(rel).is_file() {
            continue;
        }
        let surface = vendors::surface(rel, Mode::Mcp).unwrap();
        match surface.kind {
            SurfaceKind::Block => assert!(
                !p.read(rel).contains(AX_MARKERS.start),
                "{rel} has the MCP block ({context})"
            ),
            SurfaceKind::File | SurfaceKind::Json => {
                panic!("{rel} was written in cli-only mode ({context})")
            }
        }
    }
    assert!(
        !p.read("AGENTS.md").contains(AX_MARKERS.start),
        "AGENTS.md has the MCP block ({context})"
    );
    if p.exists(".mcp.json") {
        let mcp: Value = serde_json::from_str(&p.read(".mcp.json")).unwrap();
        assert!(mcp["mcpServers"].get("ax").is_none(), "{mcp} ({context})");
    }
}

/// The CLI-only surfaces of Claude Code and the baseline are there.
fn assert_cli_surfaces_of_claude(p: &Project, context: &str) {
    assert!(
        p.read("AGENTS.md").contains(AX_CLI_MARKERS.start),
        "AGENTS.md has no CLI-only block ({context})"
    );
    assert!(
        p.read(".claude/CLAUDE.md").contains(AX_CLI_MARKERS.start),
        "({context})"
    );
    for rel in [".claude/rules/ax-cli.md", ".agents/skills/ax-cli/SKILL.md"] {
        assert!(p.exists(rel), "{rel} missing ({context})");
    }
}

/// P05-R06-F03: `ax install --mode cli-only` in an ax project records the
/// mode (and withdraws the MCP-mode setup `ax init` wrote), and a later
/// `ax init` without `--mode`, `ax policy sync --fix` and the version
/// refresh of `ax upgrade` keep the project CLI-only: the CLI-only surfaces
/// stay and no MCP surface is written.
#[test]
fn a_cli_only_install_stays_cli_only_through_init_sync_and_a_version_refresh() {
    let p = Project::new();
    // P05-C01-A-F07: the mode is recorded only in an ax project.
    p.init("claude", &[]);
    assert_eq!(p.agents()["mode"], "mcp", "{}", p.agents());
    p.ok(
        &[
            "install", "--mode", "cli-only", "--target", "claude", "--yes",
        ],
        None,
    );
    assert_eq!(p.agents()["mode"], "cli-only", "{}", p.agents());
    assert_cli_surfaces_of_claude(&p, "after install");
    assert_no_mcp_surfaces(&p, "after install");

    p.init("claude", &[]);
    assert_eq!(p.agents()["mode"], "cli-only", "init kept the mode");
    assert_eq!(p.agents()["ides"], serde_json::json!(["claude"]));
    assert_no_mcp_surfaces(&p, "after init");
    assert_cli_surfaces_of_claude(&p, "after init");

    p.reseed();
    assert_no_mcp_surfaces(&p, "after policy sync --fix");
    assert_cli_surfaces_of_claude(&p, "after policy sync --fix");
    let once = p.snapshot();

    // The refresh a new ax version runs once (`ax upgrade`, then any command).
    let stamp = p.root.join(".ax").join("ide-seed-version");
    if stamp.exists() {
        std::fs::remove_file(&stamp).unwrap();
    }
    p.ok(&["policy", "sync"], None);
    assert_eq!(p.agents()["mode"], "cli-only");
    assert_eq!(p.snapshot(), once, "the version refresh changed a file");
}

/// P05-C01-A-F04/F07: `ax install --mode cli-only` outside an ax project
/// creates no `ax.json` to record the mode, and a later `ax init` without
/// an answer or `--mode` records none either; the folder stays CLI-only by
/// its instructions. `ax init --mode cli-only` records it.
#[test]
fn a_mode_is_recorded_only_when_chosen_in_an_ax_project() {
    let p = Project::new();
    let out = p.ok(
        &[
            "install", "--mode", "cli-only", "--target", "claude", "--yes",
        ],
        None,
    );
    assert!(!p.exists("ax.json"), "{}", text(&out));
    assert!(!p.exists(".ax/ax.json.lock"), "{}", text(&out));
    assert!(
        text(&out).contains("not an ax project yet"),
        "{}",
        text(&out)
    );
    assert_cli_surfaces_of_claude(&p, "after install");

    // Non-interactive, no answer: no mode is recorded, the surfaces stay
    // CLI-only.
    p.ok(&["init", "--non-interactive"], None);
    assert!(p.agents().get("mode").is_none(), "{}", p.agents());
    assert_no_mcp_surfaces(&p, "after init");
    assert_cli_surfaces_of_claude(&p, "after init");

    p.ok(&["init", "--non-interactive", "--mode", "cli-only"], None);
    assert_eq!(p.agents()["mode"], "cli-only", "{}", p.agents());
}

/// P05-R06-F06: switching a project to cli-only through `ax configure`
/// and reseeding with `ax policy sync --fix` writes the CLI-only surfaces of
/// the recorded integrations and (P05-C01-A-F01) removes ax's entry from
/// the project's MCP config; the verify then passes.
#[test]
fn a_reseed_in_recorded_cli_only_mode_writes_the_cli_surfaces() {
    let p = Project::new();
    p.init("claude", &[]);
    assert!(!p.exists(".claude/rules/ax-cli.md"));
    let mcp: Value = serde_json::from_str(&p.read(".mcp.json")).unwrap();
    assert!(mcp["mcpServers"].get("ax").is_some(), "MCP mode: {mcp}");
    p.ok(&["configure", "--mode", "cli-only"], None);
    let out = p.reseed();
    assert_cli_surfaces_of_claude(&p, "after the reseed");
    assert_no_mcp_surfaces(&p, "after the reseed");
    assert!(
        text(&out).contains(".claude/rules/ax-cli.md"),
        "{}",
        text(&out)
    );
    // The verify checks the CLI surfaces and finds them current.
    let verify = p.ok(&["policy", "sync"], None);
    assert!(!text(&verify).contains("FAIL"), "{}", text(&verify));
}

// ---------------------------------------------------------------------------
// Idempotence, Learned Memory and a project from before P05

#[test]
fn reseeding_and_a_version_refresh_change_no_bytes() {
    let p = Project::new();
    p.init("cursor claude continue gemini vscode windsurf", &[]);
    let seeded = p.surfaces();
    p.reseed();
    assert_eq!(
        p.surfaces(),
        seeded,
        "the first reseed after init changed a surface"
    );
    let once = p.snapshot();
    p.reseed();
    assert_eq!(p.snapshot(), once, "a second reseed changed a file");

    // The refresh a new ax version runs once in a project (`ax upgrade`
    // and then any command): forget the version that last seeded.
    let stamp = p.root.join(".ax").join("ide-seed-version");
    if stamp.exists() {
        std::fs::remove_file(&stamp).unwrap();
    }
    p.ok(&["policy", "sync"], None);
    assert!(stamp.exists(), "the version refresh did not run");
    assert_eq!(p.snapshot(), once, "the version refresh changed a file");
}

#[test]
fn learned_memory_is_instructed_only_while_enabled() {
    let p = Project::new();
    p.init("claude", &[]);
    for rel in ["AGENTS.md", ".claude/CLAUDE.md", ".claude/rules/ax.md"] {
        assert!(!p.read(rel).contains(LEARNED_MEMORY_HEADING), "{rel}");
    }

    set_learned(&p.home, true);
    p.reseed();
    for rel in ["AGENTS.md", ".claude/CLAUDE.md", ".claude/rules/ax.md"] {
        let content = p.read(rel);
        assert!(content.contains(LEARNED_MEMORY_HEADING), "{rel}: {content}");
        assert!(content.contains("advisory hypothesis"), "{rel}");
        // P08-SV-F05: training is not enabled, so no training text.
        assert!(!content.contains("Training is enabled"), "{rel}");
        assert!(!content.contains("`train_status`"), "{rel}");
    }

    set_learned(&p.home, false);
    p.reseed();
    for rel in ["AGENTS.md", ".claude/CLAUDE.md", ".claude/rules/ax.md"] {
        assert!(!p.read(rel).contains(LEARNED_MEMORY_HEADING), "{rel}");
    }
}

#[test]
fn learned_memory_enabled_at_init_is_in_the_first_seed() {
    let p = Project::new();
    set_learned(&p.home, true);
    p.init("cursor", &[]);
    for rel in ["AGENTS.md", ".cursor/rules/ax.mdc"] {
        assert!(p.read(rel).contains(LEARNED_MEMORY_HEADING), "{rel}");
    }
}

#[test]
fn a_project_from_before_p05_is_refreshed_without_new_vendor_files() {
    let p = Project::new();
    // ax was set up here before integrations were recorded: `.ax/` exists,
    // `ax.json` has no `agents`, and two surfaces carry an older ax block.
    std::fs::create_dir_all(p.root.join(".ax")).unwrap();
    let agents = format!("# Our agents\n\n{}\n", older_block());
    p.write("AGENTS.md", &agents);
    p.write(".claude/CLAUDE.md", &format!("{}\n", older_block()));

    // The first command of a new ax version refreshes the surfaces, and
    // `--fix` seeds again. Only the IDE half is judged here: this project
    // has no skills and rules selection, which the policy half may report.
    let out = p.run(&["policy", "sync", "--fix"], None);
    let log = text(&out);
    assert!(p.agents().get("ides").is_none(), "{}", p.agents());
    for rel in ["AGENTS.md", ".claude/CLAUDE.md"] {
        let content = p.read(rel);
        assert!(
            !content.contains("An older text ax wrote."),
            "{rel}: {content}\n{log}"
        );
        assert!(content.contains("ax_preflight"), "{rel}: {content}");
    }
    assert!(p.read("AGENTS.md").starts_with("# Our agents\n"));
    for rel in mcp_surfaces() {
        if rel != ".claude/CLAUDE.md" {
            assert!(!p.exists(rel), "{rel} created in a project from before P05");
        }
    }
}

// ---------------------------------------------------------------------------
// Doctor, uninit and the manual bootstrap

#[test]
fn doctor_names_each_integration_and_the_vendor_limitation() {
    let p = Project::new();
    p.init("cursor claude codex", &[]);
    let path = p.root.to_str().unwrap().to_string();
    let out = p.ok(&["doctor", "--json", "--path", &path], None);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let checks = report["checks"].as_array().unwrap();
    let find = |id: &str| {
        checks
            .iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("no {id} check in {report}"))
    };
    for id in ["ide_bootstrap.cursor", "ide_bootstrap.claude"] {
        let check = find(id);
        assert_eq!(check["status"], "operational", "{check}");
        for surface in check["surfaces"].as_array().unwrap() {
            assert_eq!(surface["status"], "current", "{check}");
        }
    }
    assert!(find("ide_bootstrap.codex")["detail"]
        .as_str()
        .unwrap()
        .contains("AGENTS.md"));
    assert!(find("vendor_discovery")["detail"]
        .as_str()
        .unwrap()
        .contains(vendors::LIMITATION));

    let out = p.ok(&["doctor", "--path", &path], None);
    let stdout = String::from_utf8_lossy(&out.stdout);
    for id in [
        "ide_bootstrap.cursor",
        "ide_bootstrap.claude",
        "ide_bootstrap.codex",
    ] {
        assert!(stdout.contains(id), "{id}: {stdout}");
    }
    assert!(stdout.contains(vendors::LIMITATION), "{stdout}");
}

#[test]
fn uninit_removes_unmodified_instructions_and_keeps_edited_ones() {
    let p = Project::new();
    p.init("cursor claude", &[]);
    let edited_rule = format!(
        "{}\nOur own Cursor rule line.\n",
        p.read(".cursor/rules/ax.mdc")
    );
    p.write(".cursor/rules/ax.mdc", &edited_rule);
    let agents = format!("# Our agents\n\n{}", p.read("AGENTS.md"));
    p.write("AGENTS.md", &agents);

    let out = p.ok(&["uninit", "--yes"], None);
    assert!(!p.exists(".ax"), "{}", text(&out));
    assert_eq!(p.read(".cursor/rules/ax.mdc"), edited_rule);
    assert!(
        text(&out).contains(".cursor/rules/ax.mdc"),
        "{}",
        text(&out)
    );
    assert!(!p.exists(".cursor/rules/mcp-callmcp-shape.mdc"));
    assert!(!p.exists(".claude/rules/ax.md"));
    if p.exists(".claude/CLAUDE.md") {
        assert!(!p.read(".claude/CLAUDE.md").contains(AX_MARKERS.start));
    }
    let agents_after = p.read("AGENTS.md");
    assert!(agents_after.contains("# Our agents"), "{agents_after}");
    assert!(!agents_after.contains(AX_MARKERS.start), "{agents_after}");
}

#[test]
fn uninit_keep_instructions_leaves_every_instruction_file() {
    let p = Project::new();
    p.init("cursor claude", &[]);
    let before = p.surfaces();
    assert!(!before.is_empty());
    let out = p.ok(&["uninit", "--yes", "--keep-instructions"], None);
    assert!(!p.exists(".ax"), "{}", text(&out));
    assert!(text(&out).contains("--keep-instructions"), "{}", text(&out));
    assert_eq!(p.surfaces(), before);
}

/// P05-R06-F05: `ax uninstall` also removes the unmodified ax instructions
/// of the project, keeps the user's text, and `--keep-instructions` leaves
/// them all.
#[test]
fn uninstall_removes_unmodified_instructions_unless_kept() {
    let p = Project::new();
    p.init("claude", &[]);
    let agents = format!("# Our agents\n\n{}", p.read("AGENTS.md"));
    p.write("AGENTS.md", &agents);
    let before = p.surfaces();

    let kept = p.ok(&["uninstall", "--keep-instructions"], None);
    assert!(
        text(&kept).contains("--keep-instructions"),
        "{}",
        text(&kept)
    );
    assert_eq!(p.surfaces(), before);

    let out = p.ok(&["uninstall"], None);
    let after = p.read("AGENTS.md");
    assert!(after.contains("# Our agents"), "{after}");
    assert!(!after.contains(AX_MARKERS.start), "{}", text(&out));
    assert!(!p.exists(".claude/rules/ax.md"), "{}", text(&out));
}

#[test]
fn uninstall_help_names_keep_instructions() {
    let p = Project::new();
    let out = p.ok(&["uninstall", "--help"], None);
    let help = String::from_utf8_lossy(&out.stdout);
    assert!(help.contains("--keep-instructions"), "{help}");
    assert!(
        help.contains("ax content nobody edited is removed"),
        "{help}"
    );
}

#[test]
fn uninit_help_names_keep_instructions() {
    let p = Project::new();
    let out = p.ok(&["uninit", "--help"], None);
    // The long description (not only the flag list) explains it.
    let help = String::from_utf8_lossy(&out.stdout);
    assert!(
        help.contains("ax uninit --yes --keep-instructions"),
        "{help}"
    );
    assert!(
        help.contains("ax content nobody edited is removed"),
        "{help}"
    );
}

#[test]
fn instructions_for_an_integration_print_each_location_and_its_text() {
    let p = Project::new();
    p.init("cursor", &[]);

    let out = p.ok(&["instructions", "--integration", "cursor"], None);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    for rel in [
        "AGENTS.md",
        ".cursor/rules/ax.mdc",
        ".cursor/rules/mcp-callmcp-shape.mdc",
    ] {
        assert!(stdout.contains(&format!("## `{rel}`")), "{rel}: {stdout}");
    }
    assert!(stdout.contains("documented-unverified"), "{stdout}");
    assert!(stdout.contains(vendors::LIMITATION), "{stdout}");
    assert!(stdout.contains(AX_MARKERS.start), "{stdout}");

    // The JSON form carries the exact text the seed wrote in this project.
    let out = p.ok(&["instructions", "--integration", "cursor", "--json"], None);
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["mode"], "mcp");
    let surfaces = value["surfaces"].as_array().unwrap();
    let rule = surfaces
        .iter()
        .find(|s| s["path"] == ".cursor/rules/ax.mdc")
        .unwrap_or_else(|| panic!("{value}"));
    assert_eq!(
        rule["text"].as_str().unwrap().trim_end(),
        p.read(".cursor/rules/ax.mdc").trim_end()
    );

    let unknown = p.run(&["instructions", "--integration", "notepad"], None);
    assert_eq!(unknown.status.code(), Some(INVALID), "{}", text(&unknown));
    assert!(text(&unknown).contains("notepad"), "{}", text(&unknown));
}

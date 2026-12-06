//! CLI-only install: rules, skills, agent instructions and the same agent hooks an MCP
//! install gets (turn memory, prompt hook, read guard) — no MCP server, plugins or daemon.

use std::fs;
use std::path::{Path, PathBuf};

use ax_policy::instructions::managed::{self, Refresh, AX_CLI_MARKERS};

use crate::report::{FileAction, InstallSummary, TargetReport};
use crate::targets::display_name;

const COPILOT_INSTRUCTIONS: &str = include_str!("templates/cli_only_copilot_instructions.md");
const COPILOT_SKILL: &str = include_str!("templates/cli_only_copilot_skill.md");
const CURSOR_RULE: &str = include_str!("templates/cli_only_cursor_rule.mdc");
const AGENTS_SKILL: &str = include_str!("templates/cli_only_agents_skill.md");
const AGENTS_SNIPPET: &str = include_str!("templates/cli_only_agents_snippet.md");
const WINDSURF_SNIPPET: &str = include_str!("templates/cli_only_windsurf_snippet.md");
const GEMINI_SNIPPET: &str = include_str!("templates/cli_only_gemini_snippet.md");
const CONTINUE_RULE: &str = include_str!("templates/cli_only_continue_rule.md");
const CLAUDE_RULE: &str = include_str!("templates/cli_only_claude_rule.md");
const CLINE_RULES: &str = include_str!("templates/cli_only_cline_rules.md");

const AX_CLI_START: &str = AX_CLI_MARKERS.start;
const AX_CLI_END: &str = AX_CLI_MARKERS.end;

/// Fingerprints ([`managed::legacy_fingerprint`]) of the text between the
/// markers of every CLI-only block ax wrote before blocks carried a version
/// stamp: the `AGENTS.md` / `.claude/CLAUDE.md` snippet and the Windsurf /
/// Gemini snippet of every release tag since CLI-only mode (v8.4.0) and of
/// every later commit that changed them before the templates took
/// placeholders (P03-R01). Taken from the history of
/// `src/templates/cli_only_*_snippet.md`. A block without a stamp is
/// refreshed only when its text is one of these (or the current text); any
/// other is the user's and is kept.
const LEGACY_CLI_BLOCK_FINGERPRINTS: &[u64] = &[
    0x02c9_d0c3_0ac9_6709, // v10.0.0:agents_snippet
    0x0bd1_01ea_dd6c_08b1, // v8.4.0:agents_snippet
    0x689d_3cb4_5fc8_e244, // v8.4.2:windsurf_snippet (= gemini)
    0x6d80_b967_088e_7588, // 5717401a:windsurf_snippet (= gemini)
    0x85dc_4025_5cf0_b4df, // 5717401a:agents_snippet
    0xae19_ffba_9654_0e00, // v8.4.5:agents_snippet
    0xc283_5e96_bf6a_1a42, // v10.0.0:windsurf_snippet (= gemini)
    0xee77_7c71_e770_cdad, // 92a1cf9f:agents_snippet
];

/// Fingerprints ([`managed::legacy_fingerprint`] of the text without its
/// trailing whitespace) of the whole `.github/copilot-instructions.md` and
/// `.clinerules` files earlier CLI-only installs wrote over the user's
/// file. Such a file holds only ax text, so it is replaced by the managed
/// block instead of getting a second copy appended. Same history as
/// [`LEGACY_CLI_BLOCK_FINGERPRINTS`].
const LEGACY_CLI_FILE_FINGERPRINTS: &[u64] = &[
    0x015e_34e9_dddc_eaba, // v10.0.0:cline_rules
    0x3ec8_0537_b1be_5afb, // v8.4.0:copilot_instructions
    0x4888_acde_c250_4325, // 5717401a:copilot_instructions
    0x48f6_d82a_f85e_0d06, // v10.0.0:copilot_instructions
    0x4b08_1bbf_b7cf_f0f2, // 5717401a:cline_rules
    0x656c_72c3_4692_a0ed, // v8.4.5:copilot_instructions
    0x8c35_3b4c_ea25_50e9, // v8.4.5:cline_rules
    0xa392_e58a_de36_5032, // 92a1cf9f:copilot_instructions
    0xd4d2_ddef_f6b5_9a00, // v8.4.2:cline_rules
];

/// The rule file ax writes inside a `.clinerules/` folder (Cline reads every
/// file in it); the folder's other files are the user's.
const CLINE_FOLDER_RULE: &str = ".clinerules/ax-cli.md";

/// The memory procedure every CLI-only surface teaches, verbatim. Its one
/// source is `ax_policy::instructions` (P03.A); the templates carry a
/// placeholder that `rendered` fills.
pub const MEMORY_PROCEDURE_CLI_SENTENCE: &str =
    ax_policy::instructions::workflow::MEMORY_PROCEDURE_CLI;

/// The offline procedure the CLI-only surfaces teach, verbatim (same source).
pub const OFFLINE_PROCEDURE_SENTENCE: &str = ax_policy::instructions::workflow::OFFLINE_PROCEDURE;

/// A CLI-only template with its shared-procedure placeholders filled for the
/// CLI transport.
fn rendered(template: &str) -> String {
    ax_policy::instructions::expand(template, ax_policy::instructions::Transport::Cli)
}

/// Issue reported for a CLI-only surface that does not teach the memory procedure.
pub const MISSING_MEMORY_PROCEDURE: &str = "missing memory procedure";

/// Every file a CLI-only install can write, relative to the project root.
const CLI_ONLY_FILES: &[&str] = &[
    ".github/copilot-instructions.md",
    ".github/skills/ax-cli/SKILL.md",
    ".cursor/rules/ax-cli.mdc",
    ".windsurfrules",
    ".continue/rules/ax-cli.md",
    ".claude/rules/ax-cli.md",
    ".claude/CLAUDE.md",
    "GEMINI.md",
    ".clinerules",
    ".agents/skills/ax-cli/SKILL.md",
    "AGENTS.md",
];

/// CLI-only instruction files under `project_root` that do not teach the memory procedure,
/// as `(relative path, issue)`. Files without CLI-only content are not checked.
pub fn verify_cli_only(project_root: &Path) -> Vec<(String, String)> {
    CLI_ONLY_FILES
        .iter()
        .filter_map(|rel| {
            let rel = if *rel == ".clinerules" && project_root.join(rel).is_dir() {
                CLINE_FOLDER_RULE
            } else {
                *rel
            };
            let content = fs::read_to_string(project_root.join(rel)).ok()?;
            let section = cli_only_section(&content)?;
            (!section.contains(MEMORY_PROCEDURE_CLI_SENTENCE))
                .then(|| (rel.to_string(), MISSING_MEMORY_PROCEDURE.to_string()))
        })
        .collect()
}

fn cli_only_section(content: &str) -> Option<&str> {
    // The same block the installer refreshes: markers in a fenced example
    // do not count.
    let section = match managed::block_range(content, &AX_CLI_MARKERS) {
        Some((start, end)) => &content[start..end],
        None => content,
    };
    section.contains("AX CLI-only").then_some(section)
}

const HOOKS_NOTE: &str = "Agent hooks installed as for MCP: each prompt opens a turn and each stop writes its memory through the ax CLI (AX_CLI_ONLY_NO_HOOKS=1 skips them).";

#[cfg(test)]
thread_local! {
    /// Home folder the tests let CLI-only install hooks into (none by default).
    static TEST_HOOKS_HOME: std::cell::RefCell<Option<std::path::PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// Where the agent hooks go (the user's home), or `None` to skip them.
fn hooks_home() -> Option<std::path::PathBuf> {
    if matches!(
        std::env::var("AX_CLI_ONLY_NO_HOOKS")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("1" | "true" | "yes")
    ) {
        return None;
    }
    #[cfg(test)]
    {
        TEST_HOOKS_HOME.with(|h| h.borrow().clone())
    }
    #[cfg(not(test))]
    {
        ax_utils::paths::home_dir()
    }
}

/// Distinct instruction surfaces installed when `--target` is omitted.
const DEFAULT_CLI_ONLY_TARGETS: &[&str] = &[
    "vscode", "cursor", "windsurf", "continue", "claude", "gemini", "cline",
];

/// Targets that only get the shared `AGENTS.md` + `.agents/skills/ax-cli` skill.
const SHARED_ONLY_TARGETS: &[&str] = &["zed", "jetbrains", "kiro", "codex", "hermes", "opencode"];

/// Install CLI-only agent integration for the requested targets.
///
/// Empty `selected` installs every distinct IDE instruction surface plus shared files.
/// Never writes MCP server configs, plugins or daemons. Claude Code and Cursor get the
/// same agent hooks as an MCP install (they call the `ax` CLI); `AX_CLI_ONLY_NO_HOOKS=1`
/// leaves them out.
pub fn install_cli_only(
    project_root: &Path,
    selected: &[String],
) -> Result<InstallSummary, String> {
    install_cli_only_with_force(project_root, selected, false)
}

/// [`install_cli_only`]; `force` also replaces an ax CLI-only block the user
/// edited (by default it is kept and reported in the target's notes).
/// Text outside the block is kept either way.
pub fn install_cli_only_with_force(
    project_root: &Path,
    selected: &[String],
    force: bool,
) -> Result<InstallSummary, String> {
    let targets: Vec<String> = if selected.is_empty() {
        DEFAULT_CLI_ONLY_TARGETS
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    } else {
        let mut out = Vec::new();
        for s in selected {
            let id = normalize_target(s);
            if id.is_empty() {
                continue;
            }
            if !out.iter().any(|t| t == &id) {
                out.push(id);
            }
        }
        out
    };

    let mut reports = Vec::new();
    for target in &targets {
        reports.push(install_one(project_root, target, force)?);
    }
    reports.push(install_shared(project_root, force)?);
    Ok(InstallSummary { reports })
}

fn normalize_target(raw: &str) -> String {
    let id = raw.trim().to_ascii_lowercase();
    match id.as_str() {
        "vscode" | "copilot" => "vscode".into(),
        "antigravity" => "cline".into(),
        other => other.into(),
    }
}

fn install_one(project_root: &Path, target: &str, force: bool) -> Result<TargetReport, String> {
    let (id, label): (&'static str, &'static str) = match target {
        "vscode" => ("vscode", display_name("vscode")),
        "cursor" => ("cursor", display_name("cursor")),
        "windsurf" => ("windsurf", display_name("windsurf")),
        "continue" => ("continue", display_name("continue")),
        "claude" => ("claude", display_name("claude")),
        "gemini" => ("gemini", display_name("gemini")),
        "cline" => ("cline", "Cline / Antigravity"),
        "zed" => ("zed", display_name("zed")),
        "jetbrains" => ("jetbrains", display_name("jetbrains")),
        "kiro" => ("kiro", display_name("kiro")),
        "codex" => ("codex", display_name("codex")),
        "hermes" => ("hermes", display_name("hermes")),
        "opencode" => ("opencode", display_name("opencode")),
        _ => ("other", "Other"),
    };
    let mut report = TargetReport::new(id, label);
    report.note("CLI-only mode: no MCP config, plugin or daemon installed.");

    match id {
        "vscode" => {
            // A file the user shares with ax: only the ax block is written.
            let body = rendered(COPILOT_INSTRUCTIONS);
            upsert_marked_file(
                project_root,
                project_root.join(".github").join("copilot-instructions.md"),
                &cli_block(&body),
                Some(&body),
                force,
                &mut report,
            )?;
            write_file(
                project_root,
                &mut report,
                project_root
                    .join(".github")
                    .join("skills")
                    .join("ax-cli")
                    .join("SKILL.md"),
                &rendered(COPILOT_SKILL),
            )?;
        }
        "cursor" => {
            write_file(
                project_root,
                &mut report,
                project_root
                    .join(".cursor")
                    .join("rules")
                    .join("ax-cli.mdc"),
                &rendered(CURSOR_RULE),
            )?;
            if let Some(home) = hooks_home() {
                crate::targets::install_cursor_agent_hooks(
                    &mut report,
                    home.join(".cursor").join("hooks.json"),
                );
                report.note(HOOKS_NOTE);
            }
        }
        "windsurf" => {
            upsert_marked_file(
                project_root,
                project_root.join(".windsurfrules"),
                &cli_block(&rendered(WINDSURF_SNIPPET)),
                None,
                force,
                &mut report,
            )?;
        }
        "continue" => {
            write_file(
                project_root,
                &mut report,
                project_root
                    .join(".continue")
                    .join("rules")
                    .join("ax-cli.md"),
                &rendered(CONTINUE_RULE),
            )?;
            // Explicitly do not write `.continue/mcpServers/ax.json`.
            report.note("Continue MCP server file not written (CLI-only).");
        }
        "claude" => {
            write_file(
                project_root,
                &mut report,
                project_root.join(".claude").join("rules").join("ax-cli.md"),
                &rendered(CLAUDE_RULE),
            )?;
            if let Some(home) = hooks_home() {
                crate::targets::install_claude_agent_hooks(
                    &mut report,
                    &home.join(".claude").join("settings.json"),
                )?;
                report.note(HOOKS_NOTE);
            }
            upsert_marked_file(
                project_root,
                project_root.join(".claude").join("CLAUDE.md"),
                &cli_block(&rendered(AGENTS_SNIPPET)),
                None,
                force,
                &mut report,
            )?;
        }
        "gemini" => {
            upsert_marked_file(
                project_root,
                project_root.join("GEMINI.md"),
                &cli_block(&rendered(GEMINI_SNIPPET)),
                None,
                force,
                &mut report,
            )?;
        }
        "cline" => {
            let body = rendered(CLINE_RULES);
            let path = project_root.join(".clinerules");
            if path.is_dir() {
                // Cline also reads a `.clinerules/` folder of rule files. The
                // folder and its files are the user's: ax adds its own file.
                report.note(format!(
                    ".clinerules is a folder of Cline rules; the ax CLI-only rules went to \
                     {CLINE_FOLDER_RULE} and the other files were left alone."
                ));
                upsert_marked_file(
                    project_root,
                    project_root.join(CLINE_FOLDER_RULE),
                    &cli_block(&body),
                    None,
                    force,
                    &mut report,
                )?;
            } else {
                upsert_marked_file(
                    project_root,
                    path,
                    &cli_block(&body),
                    Some(&body),
                    force,
                    &mut report,
                )?;
            }
        }
        t if SHARED_ONLY_TARGETS.contains(&t) => {
            report.note(format!(
                "{t} uses shared AGENTS.md + .agents/skills/ax-cli (no IDE-specific MCP config)."
            ));
        }
        _ => {
            report.note(format!(
                "Unknown CLI-only target '{target}' — shared AGENTS skill still installed."
            ));
        }
    }
    Ok(report)
}

fn install_shared(project_root: &Path, force: bool) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("shared", "Shared agent instructions");
    write_file(
        project_root,
        &mut report,
        project_root
            .join(".agents")
            .join("skills")
            .join("ax-cli")
            .join("SKILL.md"),
        &rendered(AGENTS_SKILL),
    )?;
    upsert_marked_file(
        project_root,
        project_root.join("AGENTS.md"),
        &cli_block(&rendered(AGENTS_SNIPPET)),
        None,
        force,
        &mut report,
    )?;
    Ok(report)
}

/// Write a file ax owns as a whole (a rule or skill file of its own),
/// atomically.
fn write_file(
    project_root: &Path,
    report: &mut TargetReport,
    path: PathBuf,
    body: &str,
) -> Result<(), String> {
    // P03-C02-A-F01: a file under a link that leads outside the project is
    // the user's; it is noted and left alone.
    if let Err(e) = managed::resolve_within(project_root, &path) {
        if managed::is_outside_project(&e) {
            report.note(e.to_string());
            report.push_file(path, FileAction::Unchanged);
            return Ok(());
        }
    }
    let action = if path.exists() {
        FileAction::Updated
    } else {
        FileAction::Created
    };
    let content = if body.ends_with('\n') {
        body.to_string()
    } else {
        format!("{body}\n")
    };
    managed::write_shared(project_root, &path, &content).map_err(|e| e.to_string())?;
    report.push_file(path, action);
    Ok(())
}

/// The unstamped CLI-only block for `text`: `text` itself when it already
/// is one (a snippet that carries its own markers), else `text` between the
/// markers, as every earlier ax wrote it.
fn cli_block(text: &str) -> String {
    let trimmed = text.trim_end();
    if trimmed.starts_with(AX_CLI_START) && trimmed.ends_with(AX_CLI_END) {
        trimmed.to_string()
    } else {
        format!("{AX_CLI_START}\n{text}\n{AX_CLI_END}")
    }
}

/// Whether `content` is a whole file an earlier CLI-only install wrote
/// (`whole`: the text this version would have written as the whole file).
fn is_ax_whole_file(content: &str, whole: &str) -> bool {
    let fingerprint = managed::legacy_fingerprint(content.trim_end());
    fingerprint == managed::legacy_fingerprint(whole.trim_end())
        || LEGACY_CLI_FILE_FINGERPRINTS.contains(&fingerprint)
}

/// Create, append or refresh the ax CLI-only block (`template`: unstamped,
/// with markers) in a file the user shares with ax. The block carries a
/// version stamp and hash ([`managed`]); an unmodified block is refreshed,
/// one the user edited is kept and reported unless `force`. Bytes outside
/// the block are never changed and every write is atomic.
///
/// `whole`: for files earlier CLI-only installs wrote as a whole
/// (`.github/copilot-instructions.md`, `.clinerules`), the text of such a
/// file; a file that holds exactly an ax text is replaced by the block.
fn upsert_marked_file(
    project_root: &Path,
    path: PathBuf,
    template: &str,
    whole: Option<&str>,
    force: bool,
    report: &mut TargetReport,
) -> Result<(), String> {
    // P03-C01-F02: a shared file that links outside the project is the
    // user's; it is reported and left alone.
    if let Err(e) = managed::resolve_within(project_root, &path) {
        if managed::is_outside_project(&e) {
            report.note(e.to_string());
            report.push_file(path, FileAction::Unchanged);
            return Ok(());
        }
    }
    let block = format!("{}\n", managed::stamped_block(template, &AX_CLI_MARKERS));
    if !path.exists() {
        managed::write_shared(project_root, &path, &block).map_err(|e| e.to_string())?;
        report.push_file(path, FileAction::Created);
        return Ok(());
    }
    let content = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let outcome = managed::refresh(
        &content,
        template,
        &AX_CLI_MARKERS,
        LEGACY_CLI_BLOCK_FINGERPRINTS,
        force,
    );
    if outcome.duplicates > 0 {
        report.note(format!(
            "{}: {} more ax CLI-only block(s) further down were left as they are; only the \
             first is refreshed, remove the extra copies by hand.",
            path.display(),
            outcome.duplicates
        ));
    }
    let written = match outcome.state {
        Refresh::Absent => match whole {
            Some(whole) if is_ax_whole_file(&content, whole) => {
                report.note(format!(
                    "{}: the CLI-only text an earlier ax wrote over the whole file is now a \
                     managed ax block; add your own text outside it.",
                    path.display()
                ));
                Some(block)
            }
            _ => Some(managed::append_block(&content, &block)),
        },
        Refresh::Current => None,
        Refresh::Updated { .. } => outcome.content,
        kept => {
            report.note(format!(
                "{}: {}",
                path.display(),
                cli_kept_reason(&kept).unwrap_or_default()
            ));
            None
        }
    };
    match written {
        Some(content) => {
            managed::write_shared(project_root, &path, &content).map_err(|e| e.to_string())?;
            report.push_file(path, FileAction::Updated);
        }
        None => report.push_file(path, FileAction::Unchanged),
    }
    Ok(())
}

/// Why a CLI-only block was kept, in words that fit `ax install` (which has
/// no `--force`).
fn cli_kept_reason(state: &Refresh) -> Option<String> {
    match state {
        Refresh::KeptModified { .. } => Some(
            "edited inside the ax CLI-only block; kept. Delete the block (both markers) and \
             install again to get the current text."
                .to_string(),
        ),
        other => other.reason(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn assert_cli_content(path: &Path) {
        let body = fs::read_to_string(path).unwrap_or_else(|_| String::new());
        assert!(!body.is_empty(), "expected non-empty {}", path.display());
        assert!(
            body.contains("ax turn")
                || body.contains("ax preflight")
                || body.contains("ax explore")
                || body.contains("ax session"),
            "{} missing CLI workflow keywords",
            path.display()
        );
    }

    #[test]
    fn default_cli_only_covers_all_ide_instruction_surfaces() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let summary = install_cli_only(root, &[]).unwrap();
        assert!(summary.reports.len() > DEFAULT_CLI_ONLY_TARGETS.len());

        for rel in [
            ".cursor/rules/ax-cli.mdc",
            ".github/copilot-instructions.md",
            ".github/skills/ax-cli/SKILL.md",
            ".agents/skills/ax-cli/SKILL.md",
            "AGENTS.md",
            ".windsurfrules",
            ".continue/rules/ax-cli.md",
            ".claude/rules/ax-cli.md",
            ".claude/CLAUDE.md",
            "GEMINI.md",
            ".clinerules",
        ] {
            let path = root.join(rel);
            assert!(path.is_file(), "missing {rel}");
            assert_cli_content(&path);
        }

        // Must not write MCP configs.
        assert!(!root
            .join(".continue")
            .join("mcpServers")
            .join("ax.json")
            .exists());
        assert!(!root.join(".cursor").join("mcp.json").exists());
        assert!(!root.join(".vscode").join("mcp.json").exists());
        assert!(!root.join(".mcp.json").exists());
    }

    /// P03-C02-A-F01: a `.claude` folder that links outside the project is
    /// left alone; the other files are written and nothing lands outside.
    #[cfg(unix)]
    #[test]
    fn a_folder_linked_outside_the_project_is_noted_and_left_alone() {
        let dir = tempdir().unwrap();
        let elsewhere = tempdir().unwrap();
        let root = dir.path();
        std::os::unix::fs::symlink(elsewhere.path(), root.join(".claude")).unwrap();
        let report = install_one(root, "claude", false).unwrap();
        assert_eq!(
            fs::read_dir(elsewhere.path()).unwrap().count(),
            0,
            "written outside the project"
        );
        assert!(
            report
                .notes
                .iter()
                .any(|n| n.contains("outside the project")),
            "{:?}",
            report.notes
        );
        let shared = install_shared(root, false).unwrap();
        assert!(shared.notes.iter().all(|n| !n.contains("outside")));
        assert!(root.join("AGENTS.md").is_file());
    }

    #[test]
    fn windsurf_target_installs_without_cursor_rule() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["windsurf".into()]).unwrap();
        assert!(root.join(".windsurfrules").is_file());
        assert!(root
            .join(".agents")
            .join("skills")
            .join("ax-cli")
            .join("SKILL.md")
            .is_file());
        assert!(root.join("AGENTS.md").is_file());
        assert!(!root
            .join(".cursor")
            .join("rules")
            .join("ax-cli.mdc")
            .exists());
        assert!(!root
            .join(".continue")
            .join("mcpServers")
            .join("ax.json")
            .exists());
    }

    #[test]
    fn zed_uses_shared_agents_only() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let summary = install_cli_only(root, &["zed".into()]).unwrap();
        assert!(root.join("AGENTS.md").is_file());
        assert!(root
            .join(".agents")
            .join("skills")
            .join("ax-cli")
            .join("SKILL.md")
            .is_file());
        assert!(!root
            .join(".cursor")
            .join("rules")
            .join("ax-cli.mdc")
            .exists());
        let zed = summary
            .reports
            .iter()
            .find(|r| r.id == "zed")
            .expect("zed report");
        assert!(
            zed.notes.iter().any(|n| n.contains("shared AGENTS.md")),
            "expected shared note, got {:?}",
            zed.notes
        );
    }

    #[test]
    fn antigravity_aliases_to_cline_rules() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["antigravity".into()]).unwrap();
        assert!(root.join(".clinerules").is_file());
        assert_cli_content(&root.join(".clinerules"));
    }

    #[test]
    fn continue_cli_only_never_writes_mcp_server() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["continue".into()]).unwrap();
        assert!(root
            .join(".continue")
            .join("rules")
            .join("ax-cli.md")
            .is_file());
        assert!(!root
            .join(".continue")
            .join("mcpServers")
            .join("ax.json")
            .exists());
    }

    #[test]
    fn every_cli_only_template_teaches_the_cli_memory_procedure() {
        for (name, body) in [
            ("copilot instructions", COPILOT_INSTRUCTIONS),
            ("copilot skill", COPILOT_SKILL),
            ("cursor rule", CURSOR_RULE),
            ("agents skill", AGENTS_SKILL),
            ("agents snippet", AGENTS_SNIPPET),
            ("windsurf snippet", WINDSURF_SNIPPET),
            ("gemini snippet", GEMINI_SNIPPET),
            ("continue rule", CONTINUE_RULE),
            ("claude rule", CLAUDE_RULE),
            ("cline rules", CLINE_RULES),
        ] {
            // The template holds placeholders, not a copy of the shared text
            // (P03.A: one source, `ax_policy::instructions`).
            assert!(
                !body.contains(MEMORY_PROCEDURE_CLI_SENTENCE),
                "{name}: copies the memory procedure instead of its placeholder"
            );
            let body = rendered(body);
            assert!(!body.contains("{{ax:"), "{name}: unfilled placeholder");
            assert_eq!(
                body.matches(MEMORY_PROCEDURE_CLI_SENTENCE).count(),
                1,
                "{name}: missing the CLI memory procedure"
            );
            assert_eq!(
                body.matches(OFFLINE_PROCEDURE_SENTENCE).count(),
                1,
                "{name}: missing the offline procedure"
            );
            assert!(!body.contains("ax_recall"), "{name}: names an MCP tool");
        }
    }

    #[test]
    fn cli_only_procedures_are_the_shared_cli_fragments() {
        use ax_policy::instructions::{memory_procedure, offline_procedure, Transport};
        assert_eq!(
            MEMORY_PROCEDURE_CLI_SENTENCE,
            memory_procedure(Transport::Cli)
        );
        assert_eq!(OFFLINE_PROCEDURE_SENTENCE, offline_procedure());
    }

    #[test]
    fn installed_cli_only_files_carry_the_offline_procedure() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &[]).unwrap();
        for rel in CLI_ONLY_FILES {
            let body = fs::read_to_string(root.join(rel)).unwrap();
            assert!(!body.contains("{{ax:"), "{rel}: unfilled placeholder");
            assert!(body.contains(OFFLINE_PROCEDURE_SENTENCE), "{rel}");
        }
    }

    #[test]
    fn a_fresh_cli_only_install_verifies_clean() {
        let dir = tempdir().unwrap();
        install_cli_only(dir.path(), &[]).unwrap();
        assert_eq!(verify_cli_only(dir.path()), Vec::<(String, String)>::new());
    }

    #[test]
    fn verify_names_a_cli_only_file_that_lost_the_memory_procedure() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &[]).unwrap();
        for rel in [".cursor/rules/ax-cli.mdc", "AGENTS.md"] {
            let path = root.join(rel);
            let body = fs::read_to_string(&path).unwrap();
            fs::write(&path, body.replace(MEMORY_PROCEDURE_CLI_SENTENCE, "")).unwrap();
        }
        assert_eq!(
            verify_cli_only(root),
            vec![
                (
                    ".cursor/rules/ax-cli.mdc".to_string(),
                    MISSING_MEMORY_PROCEDURE.to_string()
                ),
                (
                    "AGENTS.md".to_string(),
                    MISSING_MEMORY_PROCEDURE.to_string()
                ),
            ]
        );
    }

    #[test]
    fn verify_ignores_mcp_mode_files_at_cli_only_paths() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("AGENTS.md"),
            "<!-- AX_START -->\nuse ax_preflight\n<!-- AX_END -->\n",
        )
        .unwrap();
        assert!(verify_cli_only(root).is_empty());
    }

    #[test]
    fn only_the_managed_block_counts_for_the_procedure() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("AGENTS.md"),
            format!(
                "Team copy: {MEMORY_PROCEDURE_CLI_SENTENCE}\n\n{AX_CLI_START}\n## AX CLI-only\nold block\n{AX_CLI_END}\n"
            ),
        )
        .unwrap();
        assert_eq!(
            verify_cli_only(root),
            vec![(
                "AGENTS.md".to_string(),
                MISSING_MEMORY_PROCEDURE.to_string()
            )]
        );
    }

    #[test]
    fn reversed_markers_fall_back_to_the_whole_file() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("AGENTS.md"),
            format!("{AX_CLI_END}\n## AX CLI-only\nold block\n{AX_CLI_START}\n"),
        )
        .unwrap();
        assert_eq!(
            verify_cli_only(root),
            vec![(
                "AGENTS.md".to_string(),
                MISSING_MEMORY_PROCEDURE.to_string()
            )]
        );
    }

    #[test]
    fn install_with_reversed_markers_adds_a_block_and_keeps_the_text() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let original = format!("{AX_CLI_END}\n## AX CLI-only\nold block\n{AX_CLI_START}\n");
        fs::write(root.join("AGENTS.md"), &original).unwrap();
        install_cli_only(root, &[]).unwrap();
        let first = fs::read_to_string(root.join("AGENTS.md")).unwrap();
        assert!(first.starts_with(&original), "{first}");
        assert!(verify_cli_only(root).is_empty(), "{first}");
        install_cli_only(root, &[]).unwrap();
        assert_eq!(fs::read_to_string(root.join("AGENTS.md")).unwrap(), first);
    }

    #[test]
    fn reinstall_restores_the_procedure_and_keeps_user_text() {
        // Since P03-C01 the CLI-only block is stamped, and a block the user
        // edited is kept (P03-R05-F02). Repair therefore applies to an
        // unmodified block an earlier ax wrote without a stamp, here the
        // current text without its stamp line; the edited case is
        // `an_edited_cli_block_is_kept_and_reported_until_forced`.
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &[]).unwrap();
        let path = root.join("AGENTS.md");
        let body = fs::read_to_string(&path).unwrap();
        let unstamped = without_stamp(&body);
        fs::write(
            &path,
            format!("# Team\nkeep me\n\n{unstamped}\n## After\nkeep me too\n"),
        )
        .unwrap();
        install_cli_only(root, &[]).unwrap();
        let repaired = fs::read_to_string(&path).unwrap();
        assert!(repaired.contains(MEMORY_PROCEDURE_CLI_SENTENCE));
        assert!(repaired.contains("<!-- ax:instructions v="), "{repaired}");
        assert!(repaired.starts_with("# Team\nkeep me\n"));
        assert!(repaired.contains("## After\nkeep me too\n"));
        assert!(verify_cli_only(root).is_empty());
    }

    /// `content` with the stamp line after the start marker removed: the
    /// block as ax wrote it before stamps.
    fn without_stamp(content: &str) -> String {
        let stamp = content
            .lines()
            .find(|line| line.starts_with("<!-- ax:instructions v="))
            .expect("a stamped block");
        content.replacen(&format!("{stamp}\n"), "", 1)
    }

    fn notes(summary: &InstallSummary) -> Vec<String> {
        summary
            .reports
            .iter()
            .flat_map(|r| r.notes.iter().cloned())
            .collect()
    }

    #[test]
    fn copilot_instructions_keep_the_user_text() {
        // P03-R05-F01: the file used to be overwritten as a whole.
        let dir = tempdir().unwrap();
        let root = dir.path();
        let path = root.join(".github").join("copilot-instructions.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let team = "# Our Copilot rules\n\nUse tabs.  ";
        fs::write(&path, team).unwrap();
        install_cli_only(root, &["vscode".into()]).unwrap();
        let first = fs::read_to_string(&path).unwrap();
        assert!(first.starts_with(team), "{first}");
        assert!(first.contains(AX_CLI_START) && first.contains(AX_CLI_END));
        assert!(first.contains(MEMORY_PROCEDURE_CLI_SENTENCE));
        assert!(verify_cli_only(root).is_empty());
        install_cli_only(root, &["vscode".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), first);
    }

    #[test]
    fn clinerules_keep_the_user_text() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let path = root.join(".clinerules");
        let team = "# Team rules\n\nAlways run the linter.\n";
        fs::write(&path, team).unwrap();
        install_cli_only(root, &["cline".into()]).unwrap();
        let first = fs::read_to_string(&path).unwrap();
        assert!(first.starts_with(team), "{first}");
        assert!(first.contains(MEMORY_PROCEDURE_CLI_SENTENCE));
        install_cli_only(root, &["cline".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), first);
    }

    #[test]
    fn a_clinerules_folder_gets_its_own_ax_file() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let folder = root.join(".clinerules");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("team.md"), "# Team\n").unwrap();
        let summary = install_cli_only(root, &["cline".into()]).unwrap();
        assert!(folder.is_dir());
        assert_eq!(
            fs::read_to_string(folder.join("team.md")).unwrap(),
            "# Team\n"
        );
        let ax = fs::read_to_string(root.join(CLINE_FOLDER_RULE)).unwrap();
        assert!(ax.contains(MEMORY_PROCEDURE_CLI_SENTENCE));
        assert!(
            notes(&summary)
                .iter()
                .any(|n| n.contains(CLINE_FOLDER_RULE)),
            "{:?}",
            notes(&summary)
        );
        assert!(verify_cli_only(root).is_empty());
    }

    #[test]
    fn a_whole_file_an_earlier_install_wrote_becomes_the_block() {
        // The copilot and cline files the previous version wrote as a whole
        // hold only ax text: they are replaced, not given a second copy.
        let dir = tempdir().unwrap();
        let root = dir.path();
        let copilot = root.join(".github").join("copilot-instructions.md");
        fs::create_dir_all(copilot.parent().unwrap()).unwrap();
        fs::write(&copilot, format!("{}\n", rendered(COPILOT_INSTRUCTIONS))).unwrap();
        fs::write(root.join(".clinerules"), rendered(CLINE_RULES)).unwrap();
        install_cli_only(root, &["vscode".into(), "cline".into()]).unwrap();
        for (path, body) in [
            (copilot, rendered(COPILOT_INSTRUCTIONS)),
            (root.join(".clinerules"), rendered(CLINE_RULES)),
        ] {
            let written = fs::read_to_string(&path).unwrap();
            assert_eq!(
                written,
                format!(
                    "{}\n",
                    managed::stamped_block(&cli_block(&body), &AX_CLI_MARKERS)
                ),
                "{}",
                path.display()
            );
        }
    }

    #[test]
    fn an_edited_cli_block_is_kept_and_reported_until_forced() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["gemini".into()]).unwrap();
        let path = root.join("AGENTS.md");
        let body = fs::read_to_string(&path).unwrap();
        let edited = format!(
            "# Team\n\n{}",
            body.replacen(AX_CLI_END, "Our own line.\n<!-- AX_CLI_END -->", 1)
        );
        fs::write(&path, &edited).unwrap();

        let summary = install_cli_only(root, &["gemini".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
        assert!(
            notes(&summary)
                .iter()
                .any(|n| n.contains("AGENTS.md") && n.contains("kept")),
            "{:?}",
            notes(&summary)
        );

        install_cli_only_with_force(root, &["gemini".into()], true).unwrap();
        let forced = fs::read_to_string(&path).unwrap();
        assert!(forced.starts_with("# Team\n\n"), "{forced}");
        assert!(!forced.contains("Our own line."), "{forced}");
        assert!(forced.contains(MEMORY_PROCEDURE_CLI_SENTENCE));
    }

    #[test]
    fn a_stamped_cli_block_of_an_older_text_is_refreshed() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let older = managed::stamped_block(
            &format!("{AX_CLI_START}\n## AX CLI-only\nolder text\n{AX_CLI_END}"),
            &AX_CLI_MARKERS,
        );
        let path = root.join("AGENTS.md");
        fs::write(&path, format!("# Team  \n\n{older}\n\n## After\n")).unwrap();
        install_cli_only(root, &["zed".into()]).unwrap();
        let written = fs::read_to_string(&path).unwrap();
        assert!(written.starts_with("# Team  \n\n"), "{written}");
        assert!(written.ends_with("\n\n## After\n"), "{written}");
        assert!(!written.contains("older text"));
        assert!(written.contains(MEMORY_PROCEDURE_CLI_SENTENCE));
    }

    #[test]
    fn an_unknown_unstamped_cli_block_is_kept() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let path = root.join("AGENTS.md");
        let original = format!("{AX_CLI_START}\n## AX CLI-only\nhand written\n{AX_CLI_END}\n");
        fs::write(&path, &original).unwrap();
        let summary = install_cli_only(root, &["zed".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert!(notes(&summary).iter().any(|n| n.contains("kept")));
    }

    #[test]
    fn a_fenced_example_block_is_not_the_managed_block() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let path = root.join("AGENTS.md");
        let example = format!("# Notes\n\n```md\n{AX_CLI_START}\nexample\n{AX_CLI_END}\n```\n");
        fs::write(&path, &example).unwrap();
        install_cli_only(root, &["zed".into()]).unwrap();
        let written = fs::read_to_string(&path).unwrap();
        assert!(written.starts_with(&example), "{written}");
        assert!(written.contains(MEMORY_PROCEDURE_CLI_SENTENCE));
        assert_eq!(written.matches(AX_CLI_START).count(), 2);
        assert!(verify_cli_only(root).is_empty());
        install_cli_only(root, &["zed".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), written);
    }

    #[test]
    fn duplicate_cli_blocks_are_reported_and_kept() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["zed".into()]).unwrap();
        let path = root.join("AGENTS.md");
        let once = fs::read_to_string(&path).unwrap();
        let twice = format!("{once}\n{once}");
        fs::write(&path, &twice).unwrap();
        let summary = install_cli_only(root, &["zed".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), twice);
        assert!(
            notes(&summary)
                .iter()
                .any(|n| n.contains("1 more ax CLI-only block")),
            "{:?}",
            notes(&summary)
        );
    }

    #[test]
    fn legacy_cli_fingerprints_have_no_duplicates() {
        for list in [LEGACY_CLI_BLOCK_FINGERPRINTS, LEGACY_CLI_FILE_FINGERPRINTS] {
            let mut sorted = list.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), list.len());
        }
    }

    #[test]
    fn reinstalling_marked_snippets_is_idempotent() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["gemini".into(), "windsurf".into()]).unwrap();
        let first: Vec<String> = ["GEMINI.md", ".windsurfrules"]
            .iter()
            .map(|rel| fs::read_to_string(root.join(rel)).unwrap())
            .collect();
        install_cli_only(root, &["gemini".into(), "windsurf".into()]).unwrap();
        for (rel, before) in ["GEMINI.md", ".windsurfrules"].iter().zip(first) {
            assert_eq!(fs::read_to_string(root.join(rel)).unwrap(), before, "{rel}");
        }
    }

    #[test]
    fn upsert_agents_md_is_idempotent() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["cursor".into()]).unwrap();
        let first = fs::read_to_string(root.join("AGENTS.md")).unwrap();
        install_cli_only(root, &["cursor".into()]).unwrap();
        let second = fs::read_to_string(root.join("AGENTS.md")).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.matches(AX_CLI_START).count(), 1);
    }

    #[test]
    fn cli_only_installs_the_same_agent_hooks_as_mcp() {
        let dir = tempdir().unwrap();
        let home = tempdir().unwrap();
        TEST_HOOKS_HOME.with(|h| *h.borrow_mut() = Some(home.path().to_path_buf()));
        let result = install_cli_only(dir.path(), &["claude".into(), "cursor".into()]);
        TEST_HOOKS_HOME.with(|h| *h.borrow_mut() = None);
        result.unwrap();
        let claude = fs::read_to_string(home.path().join(".claude/settings.json")).unwrap();
        for hook in ["prompt-hook", "turn-hook start", "stop-hook", "read-guard"] {
            assert!(
                claude.contains(hook),
                "claude settings miss {hook}: {claude}"
            );
        }
        assert!(claude.contains("UserPromptSubmit") && claude.contains("SubagentStop"));
        let cursor = fs::read_to_string(home.path().join(".cursor/hooks.json")).unwrap();
        for hook in ["turn-hook start", "turn-hook response", "turn-hook end"] {
            assert!(cursor.contains(hook), "cursor hooks miss {hook}: {cursor}");
        }
        // Still no MCP server anywhere.
        assert!(!home.path().join(".cursor/mcp.json").exists());
        assert!(!home.path().join(".claude.json").exists());
        assert!(!dir.path().join(".mcp.json").exists());
    }
}

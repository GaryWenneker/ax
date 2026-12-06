//! CLI-only install: rules, skills, agent instructions and the same agent hooks an MCP
//! install gets (turn memory, prompt hook, read guard) — no MCP server, plugins or daemon.

use std::fs;
use std::path::{Path, PathBuf};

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

const AX_CLI_START: &str = "<!-- AX_CLI_START -->";
const AX_CLI_END: &str = "<!-- AX_CLI_END -->";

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
            let content = fs::read_to_string(project_root.join(rel)).ok()?;
            let section = cli_only_section(&content)?;
            (!section.contains(MEMORY_PROCEDURE_CLI_SENTENCE))
                .then(|| ((*rel).to_string(), MISSING_MEMORY_PROCEDURE.to_string()))
        })
        .collect()
}

fn cli_only_section(content: &str) -> Option<&str> {
    let section = match (content.find(AX_CLI_START), content.find(AX_CLI_END)) {
        (Some(start), Some(end)) if start < end => &content[start..end],
        _ => content,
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
        reports.push(install_one(project_root, target)?);
    }
    reports.push(install_shared(project_root)?);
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

fn install_one(project_root: &Path, target: &str) -> Result<TargetReport, String> {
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
            write_file(
                &mut report,
                project_root.join(".github").join("copilot-instructions.md"),
                &rendered(COPILOT_INSTRUCTIONS),
            )?;
            write_file(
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
                project_root.join(".windsurfrules"),
                &rendered(WINDSURF_SNIPPET),
                &mut report,
            )?;
        }
        "continue" => {
            write_file(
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
                project_root.join(".claude").join("CLAUDE.md"),
                &format!(
                    "{AX_CLI_START}\n{}\n{AX_CLI_END}\n",
                    rendered(AGENTS_SNIPPET)
                ),
                &mut report,
            )?;
        }
        "gemini" => {
            upsert_marked_file(
                project_root.join("GEMINI.md"),
                &rendered(GEMINI_SNIPPET),
                &mut report,
            )?;
        }
        "cline" => {
            write_file(
                &mut report,
                project_root.join(".clinerules"),
                &rendered(CLINE_RULES),
            )?;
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

fn install_shared(project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("shared", "Shared agent instructions");
    write_file(
        &mut report,
        project_root
            .join(".agents")
            .join("skills")
            .join("ax-cli")
            .join("SKILL.md"),
        &rendered(AGENTS_SKILL),
    )?;
    upsert_marked_file(
        project_root.join("AGENTS.md"),
        &format!(
            "{AX_CLI_START}\n{}\n{AX_CLI_END}\n",
            rendered(AGENTS_SNIPPET)
        ),
        &mut report,
    )?;
    Ok(report)
}

fn write_file(report: &mut TargetReport, path: PathBuf, body: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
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
    fs::write(&path, content).map_err(|e| e.to_string())?;
    report.push_file(path, action);
    Ok(())
}

/// Byte range of a well-formed managed block: an END marker that follows a
/// START marker, paired with the START closest before it. Stray or reversed
/// markers (a hand edit, a merge conflict, a quoted marker) are not a block.
fn managed_block_range(content: &str) -> Option<(usize, usize)> {
    let first_start = content.find(AX_CLI_START)?;
    let after_start = first_start + AX_CLI_START.len();
    let e = after_start + content[after_start..].find(AX_CLI_END)?;
    let s = content[..e].rfind(AX_CLI_START)?;
    Some((s, e + AX_CLI_END.len()))
}

fn upsert_marked_file(path: PathBuf, block: &str, report: &mut TargetReport) -> Result<(), String> {
    let block = if block.ends_with('\n') {
        block.to_string()
    } else {
        format!("{block}\n")
    };
    if path.exists() {
        let mut content = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        if let Some((s, end)) = managed_block_range(&content) {
            content.replace_range(s..end, block.trim_end());
            if !content.ends_with('\n') {
                content.push('\n');
            }
            fs::write(&path, &content).map_err(|e| e.to_string())?;
            report.push_file(path, FileAction::Updated);
        } else {
            if !content.ends_with('\n') {
                content.push('\n');
            }
            content.push('\n');
            content.push_str(&block);
            fs::write(&path, &content).map_err(|e| e.to_string())?;
            report.push_file(path, FileAction::Updated);
        }
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&path, &block).map_err(|e| e.to_string())?;
        report.push_file(path, FileAction::Created);
    }
    Ok(())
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
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &[]).unwrap();
        let path = root.join("AGENTS.md");
        let body = fs::read_to_string(&path).unwrap();
        let stripped = body.replace(MEMORY_PROCEDURE_CLI_SENTENCE, "");
        fs::write(
            &path,
            format!("# Team\nkeep me\n\n{stripped}\n## After\nkeep me too\n"),
        )
        .unwrap();
        install_cli_only(root, &[]).unwrap();
        let repaired = fs::read_to_string(&path).unwrap();
        assert!(repaired.contains(MEMORY_PROCEDURE_CLI_SENTENCE));
        assert!(repaired.starts_with("# Team\nkeep me\n"));
        assert!(repaired.contains("## After\nkeep me too\n"));
        assert!(verify_cli_only(root).is_empty());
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

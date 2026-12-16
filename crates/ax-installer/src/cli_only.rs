//! CLI-only install: rules, skills, agent instructions and the same agent hooks an MCP
//! install gets (turn memory, prompt hook, read guard) — no MCP server, plugins or daemon.

use std::fs;
use std::path::{Path, PathBuf};

use ax_policy::instructions::legacy;
use ax_policy::instructions::managed::{self, CommentStyle, Refresh, AX_CLI_MARKERS};
use ax_policy::instructions::sections::LearnedMemoryText;

use crate::report::{FileAction, InstallSummary, TargetReport};
use crate::targets::display_name;

const COPILOT_INSTRUCTIONS: &str = include_str!("templates/cli_only_copilot_instructions.md");
const COPILOT_SKILL: &str = include_str!("templates/cli_only_copilot_skill.md");
const CURSOR_RULE: &str = include_str!("templates/cli_only_cursor_rule.mdc");
const AGENTS_SKILL: &str = include_str!("templates/cli_only_agents_skill.md");
const MODEL_WAIT_SKILL: &str = include_str!("templates/cli_only_model_wait_skill.md");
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
/// stamp ([`legacy::CLI_BLOCKS`], shared with the MCP-mode seeding, which
/// removes these blocks in MCP mode). A block without a stamp is refreshed
/// only when its text is one of these (or the current text); any other is
/// the user's and is kept.
const LEGACY_CLI_BLOCK_FINGERPRINTS: &[u64] = legacy::CLI_BLOCKS;

/// Fingerprints of the whole `.github/copilot-instructions.md` and
/// `.clinerules` files earlier CLI-only installs wrote over the user's file
/// ([`legacy::CLI_WHOLE_SHARED_FILES`]). Such a file holds only ax text, so
/// it is replaced by the managed block instead of getting a second copy
/// appended.
const LEGACY_CLI_FILE_FINGERPRINTS: &[u64] = legacy::CLI_WHOLE_SHARED_FILES;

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
/// Antigravity documents no `.clinerules`; the Cline rules follow `cline`
/// (P05-R06-F04, the vendor table).
const SHARED_ONLY_TARGETS: &[&str] = &[
    "zed",
    "jetbrains",
    "kiro",
    "codex",
    "hermes",
    "opencode",
    "antigravity",
];

/// The rendered CLI-only block for `text` with the Learned Memory section
/// before its end marker when the learned memory provider is enabled for
/// the project (P05 decision 4); without it otherwise. The CLI variant of
/// the section: it names no MCP tool (P06-C01-A-F10). Its training text
/// only where training is enabled (P08-SV-F05).
fn learned_block(text: &str, learned: LearnedMemoryText) -> String {
    let block = cli_block(text);
    match (learned.cli_section(), block.strip_suffix(AX_CLI_END)) {
        (Some(section), Some(head)) => format!("{}\n\n{section}\n{AX_CLI_END}", head.trim_end()),
        _ => block,
    }
}

/// A whole CLI-only file's text with the Learned Memory section appended
/// when the learned memory provider is enabled (the CLI variant, with its
/// training text only where training is enabled).
fn learned_file(body: &str, learned: LearnedMemoryText) -> String {
    match learned.cli_section() {
        Some(section) => format!("{}\n\n{section}\n", body.trim_end()),
        None => body.to_string(),
    }
}

fn learned(project_root: &Path) -> LearnedMemoryText {
    LearnedMemoryText::for_project(project_root)
}

/// The shared files every CLI-only target reads, in the order notes name
/// them.
const SHARED_FILES: &[&str] = &["AGENTS.md", ".agents/skills/ax-cli/SKILL.md"];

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
    install_cli_only_with(project_root, selected, force, true)
}

/// [`install_cli_only_with_force`]; `record_mode` records `agents.mode =
/// "cli-only"` in the project (only `ax install --mode cli-only` asks for
/// that: `ax init` records the mode itself, and only from an answer or
/// `--mode`, P05-C01-A-F04). The mode is recorded only in a folder that is
/// already an ax project (P05-C01-A-F07).
pub fn install_cli_only_with(
    project_root: &Path,
    selected: &[String],
    force: bool,
    record_mode: bool,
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
    // P05-R06-F03: the project records cli-only mode, so a later `ax init`,
    // `ax upgrade` or `ax policy sync --fix` keeps it CLI-only.
    if record_mode {
        if let Some(report) = record_cli_only_mode(project_root) {
            reports.push(report);
        }
    }
    for target in &targets {
        reports.push(install_one(project_root, target, force, true)?);
    }
    let shared = install_shared(project_root, force)?;
    // P03-C03-A-F05: name only the shared files that were written.
    let written: Vec<&str> = SHARED_FILES
        .iter()
        .copied()
        .filter(|rel| {
            let path = project_root.join(rel);
            shared.files.iter().any(|f| f.path == path)
        })
        .collect();
    for report in &mut reports {
        if SHARED_ONLY_TARGETS.contains(&report.id) {
            report.note(shared_only_note(report.id, &written));
        }
    }
    reports.push(shared);
    if let Some(report) = withdraw_mcp_mode(project_root)? {
        reports.push(report);
    }
    Ok(InstallSummary { reports })
}

/// Whether `project_root` is already an ax project: it has an `.ax/`
/// folder or a project config file (`ax.json`).
fn is_ax_project(project_root: &Path) -> bool {
    project_root.join(".ax").is_dir() || ax_policy::config::config_path(project_root).is_file()
}

/// Record `agents.mode = "cli-only"` in the project's `ax.json`, keeping the
/// recorded integrations (`agents.ides`) and their recorded flag as they
/// are (P05-R06-F03). Reported as notes only; `None` when the mode was
/// already recorded. A failure to record is noted, not fatal: the CLI-only
/// files are written either way. A folder that is not an ax project yet
/// gets no `ax.json` or `.ax/` for it, only a note (P05-C01-A-F07).
fn record_cli_only_mode(project_root: &Path) -> Option<TargetReport> {
    use ax_policy::config::Mode;
    let mut integrations = ax_policy::config::integrations(project_root);
    if integrations.mode == Mode::CliOnly {
        return None;
    }
    let mut report = TargetReport::new("mode", "Agent mode");
    if !is_ax_project(project_root) {
        report.note(
            "This folder is not an ax project yet (no .ax/ or ax.json), so agents.mode was not \
             recorded; `ax init --mode cli-only` sets the project up and records it.",
        );
        return Some(report);
    }
    integrations.mode = Mode::CliOnly;
    match ax_policy::config::record_integrations(project_root, &integrations) {
        Ok(()) => report.note(
            "Recorded agents.mode = cli-only in ax.json: `ax init`, `ax upgrade` and \
             `ax policy sync --fix` keep this project CLI-only (`ax configure --mode mcp` \
             switches back).",
        ),
        Err(e) => report.note(format!(
            "agents.mode was not recorded ({e}); run `ax configure --mode cli-only`, or a \
             later `ax init` or `ax policy sync --fix` writes the MCP-mode instructions again."
        )),
    }
    Some(report)
}

/// Write or refresh the CLI-only surfaces of a project in cli-only mode
/// ([`ax_policy::ide_seed::project_mode`]) after `ax_policy`'s IDE seed,
/// which only withdraws the MCP family there (P05-R06-F06). `ax init`,
/// `ax upgrade` and `ax policy sync --fix` call this; ax-policy cannot call
/// the installer.
///
/// The targets are the recorded integrations (`agents.ides`); without a
/// recorded list, the integrations whose CLI-only surfaces ax already wrote.
/// The baseline (`AGENTS.md`, the shared CLI skill) is always written.
/// Unlike `ax install --mode cli-only` it installs no agent hooks in the
/// home folder. `force` replaces an edited ax block or file. `None` when
/// the project is in MCP mode.
///
/// With recorded integrations, the unmodified CLI-only surfaces of an
/// integration that is no longer selected are removed (plan decision 3,
/// P05-C01-A-F05; report id [`DESELECTED_REPORT`]). Cline rules a project
/// got through `antigravity` are kept while they are ax's
/// ([`ax_policy::ide_seed::cline_follows_antigravity`], P05-C01-A-F06).
/// With the mode `cli-only` recorded, ax's server entry is removed from the
/// project's own MCP configs, as `ax install --mode cli-only` does
/// (P05-C01-A-F01; report id [`MCP_ENTRIES_REPORT`]); what ax left alone
/// there is named in a report with id [`NOTICE_REPORT`].
pub fn reseed_cli_only(project_root: &Path, force: bool) -> Result<Option<InstallSummary>, String> {
    use ax_policy::config::Mode;
    if ax_policy::ide_seed::project_mode(project_root) != Mode::CliOnly {
        return Ok(None);
    }
    let integrations = ax_policy::config::integrations(project_root);
    let mut selected = if integrations.recorded {
        integrations.ides.clone()
    } else {
        existing_cli_targets(project_root)
    };
    if integrations.recorded && ax_policy::ide_seed::cline_follows_antigravity(project_root) {
        selected.push("cline".to_string());
    }
    let mut targets: Vec<String> = Vec::new();
    for raw in &selected {
        let id = normalize_target(raw);
        if !id.is_empty() && !targets.contains(&id) {
            targets.push(id);
        }
    }
    let mut reports = Vec::new();
    for target in &targets {
        reports.push(install_one(project_root, target, force, false)?);
    }
    reports.push(install_shared(project_root, force)?);
    if integrations.recorded {
        if let Some(report) = withdraw_deselected(project_root, &targets, force)? {
            reports.push(report);
        }
    }
    // `integrations` reads an absent mode as MCP: this is the recorded one.
    if integrations.mode == Mode::CliOnly {
        reports.extend(withdraw_project_mcp_entries(project_root));
    }
    Ok(Some(InstallSummary { reports }))
}

/// Report id of the CLI-only surfaces [`reseed_cli_only`] removed because
/// their integration is not selected: each note reads `path (removed — why)`.
pub const DESELECTED_REPORT: &str = "cli-deselected";

/// Report id of ax's MCP server entries [`reseed_cli_only`] removed from the
/// project's own MCP configs: each note reads `path (removed — why)`.
pub const MCP_ENTRIES_REPORT: &str = "mcp-entries";

/// Report id of notes [`reseed_cli_only`] has for the user (an MCP config
/// it left alone, with the reason).
pub const NOTICE_REPORT: &str = "notice";

/// P05-C01-A-F05: remove the unmodified CLI-only surfaces of every
/// integration `targets` (normalised ids) does not select, as `ax uninit`
/// removes them ([`remove_cli_surface`]): edited content is kept and
/// reported, a shared file is deleted only when the install history says ax
/// created it. The baseline stays. `None` when nothing was there.
fn withdraw_deselected(
    project_root: &Path,
    targets: &[String],
    force: bool,
) -> Result<Option<TargetReport>, String> {
    use ax_policy::config::Mode;
    use ax_policy::instructions::reference::vendors;
    let learned = learned(project_root);
    let mut report = TargetReport::new(DESELECTED_REPORT, "CLI-only instructions not selected");
    for rel in applicable_cli_surfaces(project_root) {
        let Some(surface) = vendors::surface(rel, Mode::CliOnly) else {
            continue;
        };
        if surface.baseline() || surface.selected_by(targets) {
            continue;
        }
        let mut extra = CliRemoval::default();
        let state = remove_cli_surface(project_root, rel, learned, force, &mut extra)?;
        match state {
            managed::Removal::Removed | managed::Removal::RemovedFile => {
                report.note(format!("{rel} (removed — its integration is not selected)"))
            }
            managed::Removal::Absent => {}
            kept => report
                .kept
                .push((project_root.join(rel), kept.reason().unwrap_or_default())),
        }
        // A further copy of the block that was kept after one was removed.
        for entry in extra.kept {
            let reason = entry
                .strip_prefix(&format!("{rel} ("))
                .and_then(|rest| rest.strip_suffix(')'))
                .unwrap_or(&entry)
                .to_string();
            report.kept.push((project_root.join(rel), reason));
        }
    }
    if report.notes.is_empty() && report.kept.is_empty() {
        return Ok(None);
    }
    Ok(Some(report))
}

/// P05-C01-A-F01: remove ax's server entry from the project's own MCP
/// configs ([`crate::targets::remove_project_mcp_entries`]) in a project
/// that recorded cli-only mode. The machine-wide configs in the home folder
/// stay. Returns the reports to add: the removed entries
/// ([`MCP_ENTRIES_REPORT`]) and what was left alone ([`NOTICE_REPORT`]). A
/// config ax cannot read (not valid JSON) is named, not fatal: the
/// instructions are reseeded either way.
fn withdraw_project_mcp_entries(project_root: &Path) -> Vec<TargetReport> {
    let mut configs = TargetReport::new(MCP_ENTRIES_REPORT, "ax MCP server entries");
    if let Err(e) = crate::targets::remove_project_mcp_entries(project_root, &mut configs) {
        configs.note(format!(
            "ax's MCP server entry was not removed from the project's MCP configs ({e}); \
             remove it by hand for cli-only mode."
        ));
    }
    let mut out = Vec::new();
    if !configs.files.is_empty() {
        let mut removed = TargetReport::new(MCP_ENTRIES_REPORT, "ax MCP server entries");
        for file in &configs.files {
            let rel = relative_id(project_root, &file.path)
                .unwrap_or_else(|| file.path.display().to_string());
            removed.note(format!(
                "{rel} (removed — ax's MCP server entry; the project uses cli-only mode)"
            ));
        }
        out.push(removed);
    }
    if !configs.notes.is_empty() {
        let mut notice = TargetReport::new(NOTICE_REPORT, "Notes");
        notice.notes = configs.notes;
        out.push(notice);
    }
    out
}

/// The integrations whose own CLI-only surfaces are in the project: a whole
/// CLI-only file, or a shared file holding the ax CLI-only block (a file of
/// the user's without the block is no evidence).
fn existing_cli_targets(project_root: &Path) -> Vec<String> {
    use ax_policy::config::Mode;
    use ax_policy::instructions::reference::vendors::{self, SurfaceKind};
    ax_policy::config::KNOWN_INTEGRATIONS
        .iter()
        .filter(|id| {
            vendors::surfaces_for(id, Mode::CliOnly)
                .iter()
                .filter(|surface| !surface.baseline())
                .any(|surface| {
                    let path = project_root.join(surface.path);
                    match surface.kind {
                        SurfaceKind::Block => fs::read_to_string(&path).is_ok_and(|content| {
                            managed::block_range(&content, &AX_CLI_MARKERS).is_some()
                        }),
                        SurfaceKind::File | SurfaceKind::Json => path.is_file(),
                    }
                })
        })
        .map(|id| (*id).to_string())
        .collect()
}

/// The note for a target that reads only the shared files.
fn shared_only_note(target: &str, written: &[&str]) -> String {
    if written.is_empty() {
        format!(
            "{target} reads only the shared files, and ax could not write them (see the shared \
             notes); no IDE-specific MCP config."
        )
    } else {
        format!(
            "{target} uses the shared {} (no IDE-specific MCP config).",
            written.join(" + ")
        )
    }
}

/// P05 decision 3: a cli-only project carries only the CLI-only family.
/// Removes ax's unmodified MCP-mode instructions
/// (`ax_policy::remove_ide_surfaces`) and ax's MCP server entry from the
/// project's own MCP configs (`crate::targets::remove_project_mcp_entries`);
/// what the user edited is kept and named. Reported as notes only, so the
/// report does not count as a configured target. `None` when nothing was
/// there.
fn withdraw_mcp_mode(project_root: &Path) -> Result<Option<TargetReport>, String> {
    let mut report = TargetReport::new("mcp-mode", "MCP-mode instructions");
    let seed = ax_policy::remove_ide_surfaces(project_root, false).map_err(|e| e.to_string())?;
    for rel in &seed.removed {
        report.note(format!(
            "{rel}: ax's MCP-mode instructions removed (cli-only mode)."
        ));
    }
    for kept in &seed.kept {
        report.note(format!(
            "{kept}: MCP-mode text left in place; remove it by hand for cli-only mode."
        ));
    }
    let mut configs = TargetReport::new("mcp-mode", "MCP-mode instructions");
    crate::targets::remove_project_mcp_entries(project_root, &mut configs)?;
    for file in &configs.files {
        report.note(format!(
            "{}: ax's MCP server entry removed (cli-only mode).",
            file.path.display()
        ));
    }
    report.notes.extend(configs.notes);
    if report.notes.is_empty() {
        return Ok(None);
    }
    report.note(
        "MCP configs in your home folder serve every project and were not changed; \
         `ax uninstall` removes ax from them.",
    );
    Ok(Some(report))
}

fn normalize_target(raw: &str) -> String {
    let id = raw.trim().to_ascii_lowercase();
    match id.as_str() {
        "vscode" | "copilot" => "vscode".into(),
        other => other.into(),
    }
}

/// Install the CLI-only surfaces of one target. `hooks`: also install the
/// agent hooks in the home folder (`ax install`; not the reseed).
fn install_one(
    project_root: &Path,
    target: &str,
    force: bool,
    hooks: bool,
) -> Result<TargetReport, String> {
    let (id, label): (&'static str, &'static str) = match target {
        "vscode" => ("vscode", display_name("vscode")),
        "cursor" => ("cursor", display_name("cursor")),
        "windsurf" => ("windsurf", display_name("windsurf")),
        "continue" => ("continue", display_name("continue")),
        "claude" => ("claude", display_name("claude")),
        "gemini" => ("gemini", display_name("gemini")),
        "cline" => ("cline", "Cline"),
        "antigravity" => ("antigravity", display_name("antigravity")),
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
    let learned = learned(project_root);

    match id {
        "vscode" => {
            // A file the user shares with ax: only the ax block is written.
            let body = rendered(COPILOT_INSTRUCTIONS);
            upsert_marked_file(
                project_root,
                project_root.join(".github").join("copilot-instructions.md"),
                &learned_block(&body, learned),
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
                &learned_file(&rendered(COPILOT_SKILL), learned),
                legacy::CLI_COPILOT_SKILL,
                force,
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
                &learned_file(&rendered(CURSOR_RULE), learned),
                legacy::CLI_CURSOR_RULE,
                force,
            )?;
            if let Some(home) = hooks.then(hooks_home).flatten() {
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
                &learned_block(&rendered(WINDSURF_SNIPPET), learned),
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
                &learned_file(&rendered(CONTINUE_RULE), learned),
                legacy::CLI_CONTINUE_RULE,
                force,
            )?;
            // Explicitly do not write `.continue/mcpServers/ax.json`.
            report.note("Continue MCP server file not written (CLI-only).");
        }
        "claude" => {
            write_file(
                project_root,
                &mut report,
                project_root.join(".claude").join("rules").join("ax-cli.md"),
                &learned_file(&rendered(CLAUDE_RULE), learned),
                legacy::CLI_CLAUDE_RULE,
                force,
            )?;
            if let Some(home) = hooks.then(hooks_home).flatten() {
                crate::targets::install_claude_agent_hooks(
                    &mut report,
                    &home.join(".claude").join("settings.json"),
                )?;
                report.note(HOOKS_NOTE);
            }
            upsert_marked_file(
                project_root,
                project_root.join(".claude").join("CLAUDE.md"),
                &learned_block(&rendered(AGENTS_SNIPPET), learned),
                None,
                force,
                &mut report,
            )?;
        }
        "gemini" => {
            upsert_marked_file(
                project_root,
                project_root.join("GEMINI.md"),
                &learned_block(&rendered(GEMINI_SNIPPET), learned),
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
                // P03-C03-A-F05: the note names the file only once it holds
                // the ax rules.
                if upsert_marked_file(
                    project_root,
                    project_root.join(CLINE_FOLDER_RULE),
                    &learned_block(&body, learned),
                    None,
                    force,
                    &mut report,
                )? {
                    report.note(format!(
                        ".clinerules is a folder of Cline rules; the ax CLI-only rules went to \
                         {CLINE_FOLDER_RULE} and the other files were left alone."
                    ));
                }
            } else {
                upsert_marked_file(
                    project_root,
                    path,
                    &learned_block(&body, learned),
                    Some(&body),
                    force,
                    &mut report,
                )?;
            }
        }
        // The note naming the shared files is added once they are written
        // (`install_cli_only_with_force`).
        t if SHARED_ONLY_TARGETS.contains(&t) => {}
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
    let learned = learned(project_root);
    write_file(
        project_root,
        &mut report,
        project_root
            .join(".agents")
            .join("skills")
            .join("ax-cli")
            .join("SKILL.md"),
        &learned_file(&rendered(AGENTS_SKILL), learned),
        legacy::CLI_AGENTS_SKILL,
        force,
    )?;
    // Main's answer-model skill, written through the managed (stamped)
    // writer like every other CLI-only file (P15-C01b: the merge kept main's
    // three-argument call).
    write_file(
        project_root,
        &mut report,
        project_root
            .join(".agents")
            .join("skills")
            .join("ax-model-wait")
            .join("SKILL.md"),
        MODEL_WAIT_SKILL,
        legacy::CLI_MODEL_WAIT_SKILL,
        force,
    )?;
    upsert_marked_file(
        project_root,
        project_root.join("AGENTS.md"),
        &learned_block(&rendered(AGENTS_SNIPPET), learned),
        None,
        force,
        &mut report,
    )?;
    Ok(report)
}

/// Write a file ax owns as a whole (a rule or skill file of its own) with a
/// version stamp ([`managed::refresh_file`], [`CommentStyle::Html`]),
/// atomically. An unmodified file (stamped, or unstamped with the current
/// text or one in `legacy_texts`) is refreshed; one the user edited, or a
/// newer ax wrote, is kept and noted unless `force`. Returns whether the
/// file is in the project (false: it lies outside and was left alone).
fn write_file(
    project_root: &Path,
    report: &mut TargetReport,
    path: PathBuf,
    body: &str,
    legacy_texts: &[u64],
    force: bool,
) -> Result<bool, String> {
    let template = whole_template(body);
    // P03-C02-A-F01: a file under a link that leads outside the project is
    // the user's; it is noted and left alone.
    let outside = |report: &mut TargetReport, path: PathBuf, e: std::io::Error| {
        report.note(e.to_string());
        report.kept.push((path.clone(), e.to_string()));
        report.push_file(path, FileAction::Skipped);
    };
    match managed::refresh_file(
        project_root,
        &path,
        &template,
        CommentStyle::Html,
        legacy_texts,
        force,
    ) {
        Err(e) if managed::is_outside_project(&e) => {
            outside(report, path, e);
            Ok(false)
        }
        Err(e) => Err(e.to_string()),
        Ok(Refresh::Absent) => {
            match managed::create_owned_file(project_root, &path, &template, CommentStyle::Html) {
                Ok(()) => {}
                Err(e) if managed::is_outside_project(&e) => {
                    outside(report, path, e);
                    return Ok(false);
                }
                Err(e) => return Err(e.to_string()),
            }
            report.push_file(path, FileAction::Created);
            Ok(true)
        }
        Ok(Refresh::Current) => {
            report.push_file(path, FileAction::Unchanged);
            Ok(true)
        }
        Ok(Refresh::Updated { .. }) => {
            report.push_file(path, FileAction::Updated);
            Ok(true)
        }
        Ok(kept) => {
            report.note(format!(
                "{}: {}",
                path.display(),
                cli_kept_file_reason(&kept).unwrap_or_default()
            ));
            report
                .kept
                .push((path.clone(), kept.file_reason().unwrap_or_default()));
            report.push_file(path, FileAction::Unchanged);
            Ok(true)
        }
    }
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
///
/// Returns whether the file is in the project (false: it lies outside and
/// was left alone).
fn upsert_marked_file(
    project_root: &Path,
    path: PathBuf,
    template: &str,
    whole: Option<&str>,
    force: bool,
    report: &mut TargetReport,
) -> Result<bool, String> {
    // P03-C01-F02: a shared file that links outside the project is the
    // user's; it is reported and left alone.
    if let Err(e) = managed::resolve_within(project_root, &path) {
        if managed::is_outside_project(&e) {
            report.note(e.to_string());
            report.kept.push((path.clone(), e.to_string()));
            report.push_file(path, FileAction::Skipped);
            return Ok(false);
        }
    }
    let block = format!("{}\n", managed::stamped_block(template, &AX_CLI_MARKERS));
    if !path.exists() {
        match managed::write_shared(project_root, &path, &block) {
            Ok(()) => {}
            Err(e) if managed::is_outside_project(&e) => {
                report.note(e.to_string());
                report.kept.push((path.clone(), e.to_string()));
                report.push_file(path, FileAction::Skipped);
                return Ok(false);
            }
            Err(e) => return Err(e.to_string()),
        }
        note_created(project_root, &path);
        report.push_file(path, FileAction::Created);
        return Ok(true);
    }
    let read = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    // P03-C01-F06: the v8.4.5 Windsurf/Gemini snippet left its lifecycle
    // paragraph after the end marker; it goes when the block is refreshed.
    let (content, stray) = match legacy::without_lifecycle_after_end(&read) {
        Some(stripped) => (stripped, true),
        None => (read, false),
    };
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
        report.kept.push((
            path.clone(),
            format!(
                "{} more ax CLI-only block(s) left as they are; remove the extra copies by hand",
                outcome.duplicates
            ),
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
        Refresh::Current if stray => Some(content),
        Refresh::Current => None,
        Refresh::Updated { .. } => outcome.content,
        kept => {
            report.note(format!(
                "{}: {}",
                path.display(),
                cli_kept_reason(&kept).unwrap_or_default()
            ));
            report
                .kept
                .push((path.clone(), kept.reason().unwrap_or_default()));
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
    Ok(true)
}

/// `path` relative to `project_root`, with `/` separators (the install
/// history's ids).
fn relative_id(project_root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(project_root).ok()?;
    Some(rel.to_string_lossy().replace('\\', "/"))
}

/// The install history, when the project has an `.ax` folder (recording
/// the mode creates it) and the history lies inside the project
/// (P03-C04-A-F02: a linked `.ax` is not this project's evidence).
fn history_path(project_root: &Path) -> Option<PathBuf> {
    let history = ax_policy::history::project_history_path(project_root);
    (project_root.join(".ax").is_dir() && managed::outside_reason(project_root, &history).is_none())
        .then_some(history)
}

/// P05-R06-F10: record that ax created the shared file at `path`, as the
/// MCP-mode seed does, so a later removal may delete it once only
/// whitespace is left. Best effort: without a history nothing is recorded,
/// and the file is then only emptied on removal.
fn note_created(project_root: &Path, path: &Path) {
    let (Some(history), Some(rel)) = (history_path(project_root), relative_id(project_root, path))
    else {
        return;
    };
    let _ = ax_policy::history::note_written(&history, "ide", &rel, false);
}

/// Whether the install history says ax created the shared file `rel` (the
/// same rule as the MCP-mode seed's): only then may a removal delete the
/// file once nothing but whitespace is left.
fn created_by_ax(project_root: &Path, rel: &str) -> bool {
    let Some(history) = history_path(project_root) else {
        return false;
    };
    let events = ax_policy::history::read_events(&history).unwrap_or_default();
    matches!(
        ax_policy::history::latest(&events, "ide", rel),
        Some("present" | "restored")
    )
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

/// The text of a whole file ax owns: `body` ending in a line break.
fn whole_template(body: &str) -> String {
    if body.ends_with('\n') {
        body.to_string()
    } else {
        format!("{body}\n")
    }
}

/// What ax writes at one CLI-only surface.
enum CliText {
    /// An unstamped block (with markers) in a shared file.
    Block(String),
    /// The unstamped text of a whole file, and the texts earlier releases
    /// wrote there.
    File(String, &'static [u64]),
}

/// The CLI-only text for the surface at `rel` (a path of the vendor table,
/// `ax_policy::instructions::reference::vendors`), as an install with
/// `learned` writes it. `None` for a path that is no CLI-only surface.
fn cli_surface(rel: &str, learned: LearnedMemoryText) -> Option<CliText> {
    let block = |template: &str| Some(CliText::Block(learned_block(&rendered(template), learned)));
    let file = |template: &str, texts: &'static [u64]| {
        Some(CliText::File(
            whole_template(&learned_file(&rendered(template), learned)),
            texts,
        ))
    };
    match rel {
        "AGENTS.md" | ".claude/CLAUDE.md" => block(AGENTS_SNIPPET),
        "GEMINI.md" => block(GEMINI_SNIPPET),
        ".windsurfrules" => block(WINDSURF_SNIPPET),
        ".github/copilot-instructions.md" => block(COPILOT_INSTRUCTIONS),
        ".clinerules" | CLINE_FOLDER_RULE => block(CLINE_RULES),
        ".agents/skills/ax-cli/SKILL.md" => file(AGENTS_SKILL, legacy::CLI_AGENTS_SKILL),
        ".github/skills/ax-cli/SKILL.md" => file(COPILOT_SKILL, legacy::CLI_COPILOT_SKILL),
        ".cursor/rules/ax-cli.mdc" => file(CURSOR_RULE, legacy::CLI_CURSOR_RULE),
        ".continue/rules/ax-cli.md" => file(CONTINUE_RULE, legacy::CLI_CONTINUE_RULE),
        ".claude/rules/ax-cli.md" => file(CLAUDE_RULE, legacy::CLI_CLAUDE_RULE),
        // Main's answer-model skill: written as is (no rendering, no learned
        // memory text), so removed against that same text (MRG-F03).
        MODEL_WAIT_SKILL_PATH => Some(CliText::File(
            whole_template(MODEL_WAIT_SKILL),
            legacy::CLI_MODEL_WAIT_SKILL,
        )),
        _ => None,
    }
}

/// Where a CLI-only install writes the answer-model skill.
const MODEL_WAIT_SKILL_PATH: &str = ".agents/skills/ax-model-wait/SKILL.md";

/// The CLI-only surfaces of `integration`, with the exact text ax writes,
/// for a manual setup (`ax instructions --integration <name> --mode
/// cli-only`). The texts are those of `project_root` (its Learned Memory
/// setting) when given. `None` for an unknown integration.
pub fn manual_bootstrap(
    project_root: Option<&Path>,
    integration: &str,
) -> Option<Vec<ax_policy::ManualSurface>> {
    use ax_policy::config::Mode;
    use ax_policy::instructions::reference::vendors;
    if !vendors::is_integration(integration) {
        return None;
    }
    let learned = project_root.map(learned).unwrap_or_default();
    let surfaces = vendors::surfaces_for(integration, Mode::CliOnly)
        .into_iter()
        .filter_map(|surface| {
            let text = match cli_surface(surface.path, learned)? {
                CliText::Block(template) => managed::stamped_block(&template, &AX_CLI_MARKERS),
                CliText::File(template, _) => managed::stamped_file(&template, CommentStyle::Html),
            };
            Some(ax_policy::ManualSurface {
                path: surface.path.to_string(),
                kind: surface.kind.as_str(),
                source: surface.source,
                status: surface.status.as_str(),
                note: surface.note,
                text,
            })
        })
        .collect();
    Some(surfaces)
}

/// Every CLI-only surface, for removal.
const CLI_SURFACES: &[&str] = &[
    "AGENTS.md",
    ".claude/CLAUDE.md",
    "GEMINI.md",
    ".windsurfrules",
    ".github/copilot-instructions.md",
    ".clinerules",
    CLINE_FOLDER_RULE,
    ".agents/skills/ax-cli/SKILL.md",
    ".github/skills/ax-cli/SKILL.md",
    ".cursor/rules/ax-cli.mdc",
    ".continue/rules/ax-cli.md",
    ".claude/rules/ax-cli.md",
    // MRG-F03: the stamped answer-model skill goes with the others.
    MODEL_WAIT_SKILL_PATH,
];

/// What [`remove_cli_surfaces`] did: the surfaces whose ax content went,
/// and the ones kept, each with the reason.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CliRemoval {
    pub removed: Vec<String>,
    pub kept: Vec<String>,
}

/// Remove ax's CLI-only content from the project (`ax uninit`): the
/// `AX_CLI_START` blocks and the whole CLI-only files, only while they are
/// ax's (stamped and unmodified, or an unstamped text an ax wrote) unless
/// `force`. Edited content, links and files outside the project are kept
/// and listed. A shared file left with nothing but whitespace is deleted
/// only when the install history says ax created it (P05-R06-F10); else
/// it is emptied and stays.
pub fn remove_cli_surfaces(project_root: &Path, force: bool) -> Result<CliRemoval, String> {
    let learned = learned(project_root);
    let mut out = CliRemoval::default();
    for rel in applicable_cli_surfaces(project_root) {
        let state = remove_cli_surface(project_root, rel, learned, force, &mut out)?;
        match state {
            managed::Removal::Removed | managed::Removal::RemovedFile => {
                out.removed.push(rel.to_string())
            }
            managed::Removal::Absent => {}
            kept => out
                .kept
                .push(format!("{rel} ({})", kept.reason().unwrap_or_default())),
        }
    }
    Ok(out)
}

/// The CLI-only surfaces that can apply to the project: `.clinerules` when
/// it is a file, ax's file in it when it is a folder.
fn applicable_cli_surfaces(project_root: &Path) -> impl Iterator<Item = &'static str> {
    let cline_folder = project_root.join(".clinerules").is_dir();
    CLI_SURFACES.iter().copied().filter(move |rel| {
        !((*rel == ".clinerules" && cline_folder) || (*rel == CLINE_FOLDER_RULE && !cline_folder))
    })
}

/// Remove ax's CLI-only content at the surface `rel` while it is ax's
/// (unless `force`); see [`remove_cli_surfaces`]. `Absent` when there is
/// nothing to remove (no file, a folder, or no CLI-only surface). Kept
/// extra copies of a block are added to `out`.
fn remove_cli_surface(
    project_root: &Path,
    rel: &str,
    learned: LearnedMemoryText,
    force: bool,
    out: &mut CliRemoval,
) -> Result<managed::Removal, String> {
    let path = project_root.join(rel);
    if fs::symlink_metadata(&path).is_err() || path.is_dir() {
        return Ok(managed::Removal::Absent);
    }
    let Some(text) = cli_surface(rel, learned) else {
        return Ok(managed::Removal::Absent);
    };
    match &text {
        CliText::Block(template) => {
            remove_cli_block(project_root, &path, template, force, out, rel)
        }
        CliText::File(template, texts) => managed::remove_owned_file(
            project_root,
            &path,
            template,
            CommentStyle::Html,
            texts,
            force,
        )
        .map_err(|e| e.to_string()),
    }
}

/// Remove the CLI-only blocks of one shared file (extra copies too), or the
/// whole file an earlier install wrote over it; the stray v8.4.5 lifecycle
/// paragraph goes with its block. Returns the state to report: removed when
/// anything went, else the first state found.
fn remove_cli_block(
    project_root: &Path,
    path: &Path,
    template: &str,
    force: bool,
    out: &mut CliRemoval,
    rel: &str,
) -> Result<managed::Removal, String> {
    use managed::Removal;
    let options = managed::RemoveOptions {
        template: Some(template),
        legacy: LEGACY_CLI_BLOCK_FINGERPRINTS,
        created_by_ax: created_by_ax(project_root, rel),
        force,
    };
    if managed::outside_reason(project_root, path).is_none() {
        if let Ok(content) = fs::read_to_string(path) {
            if let Some(stripped) = legacy::without_lifecycle_after_end(&content) {
                if managed::strip_block(&stripped, &AX_CLI_MARKERS, &options).0 == Removal::Removed
                {
                    managed::write_shared(project_root, path, &stripped)
                        .map_err(|e| e.to_string())?;
                }
            }
            // A whole file an earlier CLI-only install wrote over a shared
            // file holds only ax text.
            if managed::block_range(&content, &AX_CLI_MARKERS).is_none()
                && LEGACY_CLI_FILE_FINGERPRINTS
                    .contains(&managed::legacy_fingerprint(content.trim_end()))
            {
                return managed::remove_owned_file(
                    project_root,
                    path,
                    "",
                    CommentStyle::Html,
                    LEGACY_CLI_FILE_FINGERPRINTS,
                    force,
                )
                .map_err(|e| e.to_string());
            }
        }
    }
    let mut removed = None;
    loop {
        match managed::remove_block(project_root, path, &AX_CLI_MARKERS, &options)
            .map_err(|e| e.to_string())?
        {
            Removal::Removed => removed = Some(Removal::Removed),
            Removal::RemovedFile => return Ok(Removal::RemovedFile),
            Removal::Absent => return Ok(removed.unwrap_or(Removal::Absent)),
            kept => {
                if removed.is_some() {
                    // Report the kept copy too; the removal is reported by
                    // the caller.
                    out.kept
                        .push(format!("{rel} ({})", kept.reason().unwrap_or_default()));
                    return Ok(Removal::Removed);
                }
                return Ok(kept);
            }
        }
    }
}

/// Why a whole CLI-only file was kept, in words that fit `ax install`.
fn cli_kept_file_reason(state: &Refresh) -> Option<String> {
    match state {
        Refresh::KeptModified { .. } => Some(
            "edited after ax wrote it; kept. Delete the file and install again to get the \
             current text."
                .to_string(),
        ),
        other => other.reason(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary folder, with this thread's machine configuration
    /// isolated (P05-R06-F14): the developer's `~/.ax/config.json` (Learned
    /// Memory) never changes the seeded text these tests assert.
    fn tempdir() -> std::io::Result<tempfile::TempDir> {
        ax_policy::instructions::sections::set_test_machine_config(Some(None));
        tempfile::tempdir()
    }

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
        let report = install_one(root, "claude", false, false).unwrap();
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

    /// P05-R06-F04: the Cline rules follow `cline`; Antigravity reads the
    /// shared files.
    #[test]
    fn cline_gets_the_cline_rules_and_antigravity_the_shared_files() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["cline".into()]).unwrap();
        assert!(root.join(".clinerules").is_file());
        assert_cli_content(&root.join(".clinerules"));

        let dir = tempdir().unwrap();
        let root = dir.path();
        let summary = install_cli_only(root, &["antigravity".into()]).unwrap();
        assert!(!root.join(".clinerules").exists());
        assert!(root.join("AGENTS.md").is_file());
        let antigravity = summary
            .reports
            .iter()
            .find(|r| r.id == "antigravity")
            .expect("antigravity report");
        assert!(
            antigravity
                .notes
                .iter()
                .any(|n| n.contains("shared AGENTS.md")),
            "{:?}",
            antigravity.notes
        );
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

    /// P05-R03: whole CLI-only files carry a stamp. An unmodified one is
    /// refreshed, an edited one is kept and noted, and `force` replaces it.
    #[test]
    fn whole_cli_files_are_stamped_and_an_edited_one_is_kept() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["cursor".into()]).unwrap();
        let rule = root.join(".cursor/rules/ax-cli.mdc");
        let written = fs::read_to_string(&rule).unwrap();
        assert!(written.contains("<!-- ax:instructions v="), "{written}");
        assert_eq!(
            managed::file_stamp_state(&written),
            managed::StampState::Unmodified {
                version: managed::INSTRUCTIONS_VERSION
            }
        );

        let edited = format!("{written}\nOur own line.\n");
        fs::write(&rule, &edited).unwrap();
        let summary = install_cli_only(root, &["cursor".into()]).unwrap();
        assert_eq!(fs::read_to_string(&rule).unwrap(), edited);
        assert!(
            notes(&summary)
                .iter()
                .any(|n| n.contains("ax-cli.mdc") && n.contains("kept")),
            "{:?}",
            notes(&summary)
        );
        install_cli_only_with_force(root, &["cursor".into()], true).unwrap();
        assert_eq!(fs::read_to_string(&rule).unwrap(), written);

        // The unstamped text an earlier install wrote is refreshed.
        fs::write(&rule, without_stamp(&written)).unwrap();
        install_cli_only(root, &["cursor".into()]).unwrap();
        assert_eq!(fs::read_to_string(&rule).unwrap(), written);
    }

    /// P03-C01-F06: the stray lifecycle paragraph of the v8.4.5 snippet
    /// goes when the block is refreshed; other text after the block stays.
    #[test]
    fn the_stray_lifecycle_paragraph_goes_on_refresh() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["windsurf".into()]).unwrap();
        let path = root.join(".windsurfrules");
        let clean = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            format!(
                "{}\n\n{}\n",
                clean.trim_end(),
                legacy::CLI_LIFECYCLE_AFTER_END
            ),
        )
        .unwrap();
        install_cli_only(root, &["windsurf".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), clean);

        let own = format!("{}\n\nOur own paragraph.\n", clean.trim_end());
        fs::write(&path, &own).unwrap();
        install_cli_only(root, &["windsurf".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), own);
    }

    /// P05 decision 3: switching a project from MCP to cli-only mode removes
    /// ax's unmodified MCP-mode instructions and ax's entry in the project's
    /// MCP configs; other servers and the user's text stay.
    #[test]
    fn a_cli_only_install_removes_the_mcp_mode_surfaces_and_entries() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        ax_policy::config::record_integrations(
            root,
            &ax_policy::config::Integrations {
                ides: ax_policy::config::KNOWN_INTEGRATIONS
                    .iter()
                    .map(|id| id.to_string())
                    .collect(),
                mode: ax_policy::config::Mode::Mcp,
                recorded: true,
            },
        )
        .unwrap();
        fs::write(root.join("AGENTS.md"), "# Team\n").unwrap();
        ax_policy::seed_ide_agent_workflow(root).unwrap();
        assert!(fs::read_to_string(root.join("AGENTS.md"))
            .unwrap()
            .contains("<!-- AX_START -->"));
        fs::write(
            root.join(".mcp.json"),
            r#"{"mcpServers": {"ax": {"command": "ax"}, "other": {"command": "other"}}}"#,
        )
        .unwrap();

        let summary = install_cli_only(root, &["claude".into(), "cursor".into()]).unwrap();
        let agents = fs::read_to_string(root.join("AGENTS.md")).unwrap();
        assert!(agents.starts_with("# Team\n"), "{agents}");
        assert!(!agents.contains("<!-- AX_START -->"), "{agents}");
        assert!(agents.contains(AX_CLI_START));
        assert!(!root.join(".cursor/rules/ax.mdc").exists());
        assert!(!root.join(".claude/rules/ax.md").exists());
        assert!(!root.join(".continue/mcpServers/ax.json").exists());
        assert!(root.join(".cursor/rules/ax-cli.mdc").is_file());
        let mcp: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(".mcp.json")).unwrap()).unwrap();
        assert!(mcp["mcpServers"].get("ax").is_none(), "{mcp}");
        assert!(mcp["mcpServers"].get("other").is_some(), "{mcp}");
        let report = summary
            .reports
            .iter()
            .find(|r| r.id == "mcp-mode")
            .expect("the MCP-mode removal is reported");
        assert!(report.files.is_empty(), "notes only: {:?}", report.files);
        assert!(
            report
                .notes
                .iter()
                .any(|n| n.contains(".cursor/rules/ax.mdc")),
            "{:?}",
            report.notes
        );
        assert!(verify_cli_only(root).is_empty());
    }

    /// P03-C03-A-F05: the `.clinerules` folder note names the ax file only
    /// when it was written.
    #[cfg(unix)]
    #[test]
    fn the_clinerules_folder_note_names_only_a_written_file() {
        let dir = tempdir().unwrap();
        let elsewhere = tempdir().unwrap();
        let root = dir.path();
        std::os::unix::fs::symlink(elsewhere.path(), root.join(".clinerules")).unwrap();
        let summary = install_cli_only(root, &["cline".into()]).unwrap();
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
        assert!(
            !notes(&summary)
                .iter()
                .any(|n| n.contains("the ax CLI-only rules went to")),
            "{:?}",
            notes(&summary)
        );
    }

    /// `ax uninit`: the CLI-only content goes while it is ax's; edited
    /// content and the user's text stay.
    #[test]
    fn removing_the_cli_surfaces_keeps_edited_content_and_user_text() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        // An ax project: the install history records the files ax created.
        fs::create_dir(root.join(".ax")).unwrap();
        fs::write(root.join("GEMINI.md"), "# Our Gemini notes\n").unwrap();
        install_cli_only(root, &[]).unwrap();
        let rule = root.join(".claude/rules/ax-cli.md");
        let edited = format!("{}\nOurs.\n", fs::read_to_string(&rule).unwrap());
        fs::write(&rule, &edited).unwrap();

        let removal = remove_cli_surfaces(root, false).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("GEMINI.md")).unwrap(),
            "# Our Gemini notes\n"
        );
        assert_eq!(fs::read_to_string(&rule).unwrap(), edited);
        assert!(
            removal
                .kept
                .iter()
                .any(|k| k.starts_with(".claude/rules/ax-cli.md (")),
            "{removal:?}"
        );
        for rel in [
            "AGENTS.md",
            ".agents/skills/ax-cli/SKILL.md",
            ".cursor/rules/ax-cli.mdc",
            ".windsurfrules",
            ".clinerules",
            ".github/copilot-instructions.md",
            // MRG-F03: the stamped answer-model skill goes too.
            MODEL_WAIT_SKILL_PATH,
        ] {
            assert!(!root.join(rel).exists(), "{rel}: {removal:?}");
            assert!(removal.removed.iter().any(|r| r == rel), "{rel}");
        }
    }

    /// MRG-F03: `ax uninit` removes the answer-model skill while it is ax's,
    /// and keeps an edited one.
    #[test]
    fn removing_the_cli_surfaces_handles_the_model_wait_skill() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join(".ax")).unwrap();
        install_cli_only(root, &[]).unwrap();
        let skill = root.join(MODEL_WAIT_SKILL_PATH);
        assert!(skill.is_file(), "the install writes the skill");
        let edited = format!("{}\nOur own note.\n", fs::read_to_string(&skill).unwrap());
        fs::write(&skill, &edited).unwrap();
        let removal = remove_cli_surfaces(root, false).unwrap();
        assert_eq!(fs::read_to_string(&skill).unwrap(), edited);
        assert!(
            removal
                .kept
                .iter()
                .any(|k| k.starts_with(&format!("{MODEL_WAIT_SKILL_PATH} ("))),
            "{removal:?}"
        );
        // Unedited, it goes.
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join(".ax")).unwrap();
        install_cli_only(root, &[]).unwrap();
        let removal = remove_cli_surfaces(root, false).unwrap();
        assert!(!root.join(MODEL_WAIT_SKILL_PATH).exists(), "{removal:?}");
        assert!(removal.removed.iter().any(|r| r == MODEL_WAIT_SKILL_PATH));
    }

    /// P05-R06-F10: a shared file ax did not create (by the install history)
    /// is emptied, never deleted, when its ax block goes; one ax created is
    /// deleted.
    #[test]
    fn a_shared_file_is_deleted_only_when_the_history_says_ax_created_it() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join(".ax")).unwrap();
        // The user's AGENTS.md, holding only whitespace before ax's block.
        fs::write(root.join("AGENTS.md"), "\n").unwrap();
        install_cli_only(root, &["gemini".into()]).unwrap();
        assert!(fs::read_to_string(root.join("AGENTS.md"))
            .unwrap()
            .contains(AX_CLI_START));
        assert!(root.join("GEMINI.md").is_file());

        let removal = remove_cli_surfaces(root, false).unwrap();
        assert!(
            removal.removed.iter().any(|r| r == "AGENTS.md"),
            "{removal:?}"
        );
        let agents = fs::read_to_string(root.join("AGENTS.md")).expect("the user's file stays");
        assert!(agents.trim().is_empty(), "{agents:?}");
        assert!(!root.join("GEMINI.md").exists(), "ax created GEMINI.md");

        // Without an install history nothing proves ax created a file.
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join(".ax")).unwrap();
        install_cli_only(root, &["gemini".into()]).unwrap();
        let history = ax_policy::history::project_history_path(root);
        assert!(history.is_file(), "the install recorded what it created");
        fs::remove_file(&history).unwrap();
        remove_cli_surfaces(root, false).unwrap();
        let gemini = fs::read_to_string(root.join("GEMINI.md")).expect("emptied, not deleted");
        assert!(gemini.trim().is_empty(), "{gemini:?}");
    }

    /// P05-R06-F03: `ax install --mode cli-only` records the mode and keeps
    /// the recorded integrations.
    #[test]
    fn a_cli_only_install_records_the_mode_and_keeps_the_integrations() {
        use ax_policy::config::{Integrations, Mode};
        let dir = tempdir().unwrap();
        let root = dir.path();
        ax_policy::config::record_integrations(
            root,
            &Integrations {
                ides: vec!["claude".into()],
                mode: Mode::Mcp,
                recorded: true,
            },
        )
        .unwrap();
        let summary = install_cli_only(root, &["claude".into()]).unwrap();
        let recorded = ax_policy::config::integrations(root);
        assert_eq!(recorded.mode, Mode::CliOnly);
        assert_eq!(recorded.ides, vec!["claude".to_string()]);
        assert!(recorded.recorded);
        assert!(notes(&summary)
            .iter()
            .any(|n| n.contains("agents.mode = cli-only")));
        // Already recorded: no second note.
        let again = install_cli_only(root, &["claude".into()]).unwrap();
        assert!(!again.reports.iter().any(|r| r.id == "mode"));

        // A project without a list keeps having none.
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join(".ax")).unwrap();
        install_cli_only(dir.path(), &[]).unwrap();
        let recorded = ax_policy::config::integrations(dir.path());
        assert_eq!(recorded.mode, Mode::CliOnly);
        assert!(!recorded.recorded);

        // P05-C01-A-F04: the installer `ax init` runs records nothing.
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join(".ax")).unwrap();
        let summary = install_cli_only_with(dir.path(), &["claude".into()], false, false).unwrap();
        assert!(!summary.reports.iter().any(|r| r.id == "mode"));
        assert!(!dir.path().join("ax.json").exists());
    }

    /// P05-C01-A-F07: outside an ax project (no `.ax/`, no `ax.json`) the
    /// install writes the CLI-only files but creates no `ax.json` or `.ax/`
    /// to record the mode; it says how to record it.
    #[test]
    fn a_cli_only_install_outside_an_ax_project_records_nothing() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let summary = install_cli_only(root, &["cursor".into()]).unwrap();
        assert!(root.join(".cursor/rules/ax-cli.mdc").is_file());
        assert!(!root.join("ax.json").exists());
        assert!(!root.join(".ax").exists());
        assert!(notes(&summary)
            .iter()
            .any(|n| n.contains("not an ax project yet")));
        // The heuristic still reads the folder as CLI-only.
        assert_eq!(
            ax_policy::ide_seed::project_mode(root),
            ax_policy::config::Mode::CliOnly
        );
    }

    /// P05-R06-F06: the reseed writes the CLI-only surfaces of the recorded
    /// integrations (and the baseline), installs no hooks and leaves the
    /// project alone in MCP mode.
    #[test]
    fn the_reseed_writes_the_recorded_cli_only_surfaces() {
        use ax_policy::config::{Integrations, Mode};
        let dir = tempdir().unwrap();
        let root = dir.path();
        assert!(reseed_cli_only(root, false).unwrap().is_none(), "MCP mode");
        assert!(!root.join("AGENTS.md").exists());

        ax_policy::config::record_integrations(
            root,
            &Integrations {
                ides: vec!["cursor".into(), "cline".into()],
                mode: Mode::CliOnly,
                recorded: true,
            },
        )
        .unwrap();
        let home = tempdir().unwrap();
        TEST_HOOKS_HOME.with(|h| *h.borrow_mut() = Some(home.path().to_path_buf()));
        let summary = reseed_cli_only(root, false)
            .unwrap()
            .expect("cli-only mode");
        TEST_HOOKS_HOME.with(|h| *h.borrow_mut() = None);
        assert!(summary.reports.iter().all(|r| r.id != "mcp-mode"));
        for rel in [
            "AGENTS.md",
            ".agents/skills/ax-cli/SKILL.md",
            ".cursor/rules/ax-cli.mdc",
            ".clinerules",
        ] {
            assert!(root.join(rel).is_file(), "{rel}");
        }
        assert!(!root.join(".claude/rules/ax-cli.md").exists());
        assert_eq!(
            fs::read_dir(home.path()).unwrap().count(),
            0,
            "no hooks in the home folder"
        );
        assert!(verify_cli_only(root).is_empty());
        // Idempotent.
        let again = reseed_cli_only(root, false).unwrap().unwrap();
        assert!(again
            .reports
            .iter()
            .flat_map(|r| r.files.iter())
            .all(|f| f.action == FileAction::Unchanged));
    }

    /// P05-C01-A-F01: a reseed in recorded cli-only mode removes ax's entry
    /// from the project's MCP configs and keeps the other servers.
    #[test]
    fn the_reseed_in_recorded_cli_only_mode_removes_the_project_mcp_entries() {
        use ax_policy::config::{Integrations, Mode};
        let dir = tempdir().unwrap();
        let root = dir.path();
        ax_policy::config::record_integrations(
            root,
            &Integrations {
                ides: vec!["claude".into()],
                mode: Mode::CliOnly,
                recorded: true,
            },
        )
        .unwrap();
        fs::write(
            root.join(".mcp.json"),
            r#"{"mcpServers": {"ax": {"command": "ax"}, "other": {"command": "other"}}}"#,
        )
        .unwrap();
        let summary = reseed_cli_only(root, false)
            .unwrap()
            .expect("cli-only mode");
        let mcp: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(".mcp.json")).unwrap()).unwrap();
        assert!(mcp["mcpServers"].get("ax").is_none(), "{mcp}");
        assert!(mcp["mcpServers"].get("other").is_some(), "{mcp}");
        let report = summary
            .reports
            .iter()
            .find(|r| r.id == MCP_ENTRIES_REPORT)
            .expect("the removal is reported");
        assert!(
            report
                .notes
                .iter()
                .any(|n| n.starts_with(".mcp.json (removed")),
            "{:?}",
            report.notes
        );

        // Without a recorded mode (the heuristic) the MCP configs stay.
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only_with(root, &["claude".into()], false, false).unwrap();
        let config = r#"{"mcpServers": {"ax": {"command": "ax"}}}"#;
        fs::write(root.join(".mcp.json"), config).unwrap();
        reseed_cli_only(root, false)
            .unwrap()
            .expect("cli-only by the heuristic");
        assert_eq!(fs::read_to_string(root.join(".mcp.json")).unwrap(), config);
    }

    /// P05-C01-A-F05: with recorded integrations the reseed removes the
    /// unmodified CLI-only surfaces of an integration no longer selected,
    /// keeps edited ones, the user's text and the baseline.
    #[test]
    fn the_reseed_removes_the_cli_surfaces_of_deselected_integrations() {
        use ax_policy::config::{Integrations, Mode};
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join(".ax")).unwrap();
        let record = |ides: &[&str]| {
            ax_policy::config::record_integrations(
                root,
                &Integrations {
                    ides: ides.iter().map(|id| id.to_string()).collect(),
                    mode: Mode::CliOnly,
                    recorded: true,
                },
            )
            .unwrap();
        };
        record(&["claude", "cursor", "gemini", "windsurf"]);
        fs::write(root.join("GEMINI.md"), "# Our Gemini notes\n").unwrap();
        reseed_cli_only(root, false).unwrap().unwrap();
        assert!(root.join(".cursor/rules/ax-cli.mdc").is_file());
        assert!(root.join(".windsurfrules").is_file());
        let windsurf = root.join(".windsurfrules");
        let edited = fs::read_to_string(&windsurf).unwrap().replacen(
            "## AX CLI-only",
            "## AX CLI-only (ours)",
            1,
        );
        fs::write(&windsurf, &edited).unwrap();

        record(&["claude"]);
        let summary = reseed_cli_only(root, false).unwrap().unwrap();
        assert!(!root.join(".cursor/rules/ax-cli.mdc").exists());
        assert_eq!(
            fs::read_to_string(root.join("GEMINI.md")).unwrap(),
            "# Our Gemini notes\n"
        );
        assert_eq!(fs::read_to_string(&windsurf).unwrap(), edited);
        assert!(root.join(".claude/rules/ax-cli.md").is_file());
        assert!(fs::read_to_string(root.join("AGENTS.md"))
            .unwrap()
            .contains(AX_CLI_START));
        let report = summary
            .reports
            .iter()
            .find(|r| r.id == DESELECTED_REPORT)
            .expect("the removal is reported");
        for rel in [".cursor/rules/ax-cli.mdc", "GEMINI.md"] {
            assert!(
                report
                    .notes
                    .iter()
                    .any(|n| n.starts_with(&format!("{rel} (removed"))),
                "{rel}: {:?}",
                report.notes
            );
        }
        assert!(
            report.kept.iter().any(|(path, _)| path == &windsurf),
            "{:?}",
            report.kept
        );
        // Nothing left to remove: no report.
        let again = reseed_cli_only(root, false).unwrap().unwrap();
        let removed = again
            .reports
            .iter()
            .find(|r| r.id == DESELECTED_REPORT)
            .map(|r| r.notes.clone())
            .unwrap_or_default();
        assert!(removed.is_empty(), "{removed:?}");
    }

    /// P05-C01-A-F06: Cline rules a cli-only project got through
    /// `antigravity` (before `cline` could be recorded) stay and are
    /// refreshed while they are ax's; once edited they are the user's and
    /// a deselection keeps them.
    #[test]
    fn cline_rules_recorded_through_antigravity_stay_in_the_cli_reseed() {
        use ax_policy::config::{Integrations, Mode};
        let dir = tempdir().unwrap();
        let root = dir.path();
        let record = |ides: &[&str]| {
            ax_policy::config::record_integrations(
                root,
                &Integrations {
                    ides: ides.iter().map(|id| id.to_string()).collect(),
                    mode: Mode::CliOnly,
                    recorded: true,
                },
            )
            .unwrap();
        };
        record(&["antigravity", "cline"]);
        reseed_cli_only(root, false).unwrap().unwrap();
        let written = fs::read_to_string(root.join(".clinerules")).unwrap();
        assert!(written.contains(AX_CLI_START));

        record(&["antigravity"]);
        assert!(ax_policy::ide_seed::cline_follows_antigravity(root));
        let summary = reseed_cli_only(root, false).unwrap().unwrap();
        assert_eq!(
            fs::read_to_string(root.join(".clinerules")).unwrap(),
            written
        );
        assert!(summary.reports.iter().any(|r| r.id == "cline"));
        assert!(!summary.reports.iter().any(|r| r.id == DESELECTED_REPORT));
    }

    /// P05 decision 6: the CLI-only text and locations for one integration
    /// are exactly what an install writes.
    #[test]
    fn manual_cli_bootstrap_matches_what_an_install_writes() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        install_cli_only(root, &["cursor".into()]).unwrap();
        let surfaces = manual_bootstrap(Some(root), "cursor").unwrap();
        let paths: Vec<&str> = surfaces.iter().map(|s| s.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "AGENTS.md",
                ".agents/skills/ax-cli/SKILL.md",
                ".cursor/rules/ax-cli.mdc"
            ]
        );
        assert_eq!(
            fs::read_to_string(root.join(".cursor/rules/ax-cli.mdc")).unwrap(),
            surfaces[2].text
        );
        assert_eq!(
            fs::read_to_string(root.join("AGENTS.md")).unwrap(),
            format!("{}\n", surfaces[0].text)
        );
        assert!(manual_bootstrap(None, "notepad").is_none());
    }

    /// P08-SV-F05: the CLI-only Learned Memory text mentions training only
    /// where training is enabled (learned memory on, the machine enables
    /// training with a trainer, the project does not switch it off).
    #[test]
    fn training_text_follows_the_training_gate() {
        use ax_policy::instructions::sections::{
            self, LEARNED_MEMORY_HEADING, LEARNED_MEMORY_TRAINING_CLI_SECTION,
        };
        const LEARNED: &str =
            r#"{"memoryProviders": {"enabled": true, "providers": {"learned": true}}}"#;
        const TRAINING: &str = r#"{"memoryProviders": {"enabled": true, "providers": {"learned": true}}, "learnedMemory": {"training": {"enabled": true, "trainer": {"command": ["/opt/trainer/bin/train"]}}}}"#;
        let machine = tempfile::tempdir().unwrap();
        let config = machine.path().join("config.json");
        let seed = |machine_text: &str, project: Option<&str>| {
            let dir = tempdir().unwrap();
            fs::write(&config, machine_text).unwrap();
            sections::set_test_machine_config(Some(Some(config.clone())));
            if let Some(project) = project {
                fs::write(dir.path().join("ax.json"), project).unwrap();
            }
            install_cli_only(dir.path(), &["zed".into()]).unwrap();
            let agents = fs::read_to_string(dir.path().join("AGENTS.md")).unwrap();
            sections::set_test_machine_config(Some(None));
            agents
        };

        let learned = seed(LEARNED, None);
        assert!(learned.contains(LEARNED_MEMORY_HEADING), "{learned}");
        assert!(!learned.contains("Training is enabled"), "{learned}");
        assert!(!learned.contains("`ax learned-memory train --dry-run`"));

        let training = seed(TRAINING, None);
        assert_eq!(
            training
                .matches(LEARNED_MEMORY_TRAINING_CLI_SECTION)
                .count(),
            1,
            "{training}"
        );
        assert!(!training.contains("`train_status`"), "{training}");

        let restricted = seed(
            TRAINING,
            Some(r#"{"learnedMemory": {"training": {"enabled": false}}}"#),
        );
        assert!(restricted.contains(LEARNED_MEMORY_HEADING), "{restricted}");
        assert!(!restricted.contains("Training is enabled"), "{restricted}");
    }
}

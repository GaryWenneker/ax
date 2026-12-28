//! Agent target installers — CG: installer/targets/*.ts

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::report::{FileAction, InstallSummary, TargetReport};
use crate::cli_catalog::{catalog_entry, detect_cli_available};
use crate::cli_install::cli_installable;
use crate::command_center;
use crate::detect::app_installed_here;
use crate::hooks::{self, GuardIde};

pub const TARGETS: &[&str] = &[
    "claude",
    "cursor",
    "codex",
    "opencode",
    "hermes",
    "gemini",
    "antigravity",
    "kiro",
    "vscode",
    "windsurf",
    "zed",
    "continue",
    "jetbrains",
];

pub fn display_name(target: &str) -> &'static str {
    match target {
        "claude" => "Claude Code",
        "cursor" => "Cursor",
        "codex" => "Codex CLI",
        "opencode" => "opencode",
        "hermes" => "Hermes Agent",
        "gemini" => "Gemini CLI",
        "antigravity" => "Antigravity IDE",
        "kiro" => "Kiro",
        "vscode" => "VS Code (Copilot Chat)",
        "vscode-user" => "VS Code user MCP (workspaceless chats)",
        "windsurf" => "Windsurf (Cascade)",
        "zed" => "Zed",
        "continue" => "Continue",
        "jetbrains" => "JetBrains IDEs",
        _ => "Unknown",
    }
}

/// Installed on this machine: the CLI resolves or the app is present. Config folders don't count.
pub fn is_detected(target: &str) -> bool {
    detect_cli_available(target) || app_present(target)
}

/// JetBrains has no single app; each product creates its own config folder on first launch.
fn app_present(target: &str) -> bool {
    match target {
        "jetbrains" => !command_center::jetbrains_dirs_here().is_empty(),
        _ => app_installed_here(target),
    }
}

/// Whether the Command Center is present in this IDE; `None` for terminal agents.
fn panel_status(target: &str) -> Option<bool> {
    match target {
        "jetbrains" => Some(command_center::jetbrains_dirs_here().iter().any(|d| {
            d.join("plugins")
                .join(command_center::JETBRAINS_JAR)
                .is_file()
        })),
        "zed" => Some(
            zed_tasks_path()
                .ok()
                .and_then(|p| fs::read_to_string(p).ok())
                .is_some_and(|c| command_center::zed_has_ax_task(&c)),
        ),
        t if command_center::is_vscode_family(t) => {
            Some(command_center::vscode_panel_listed_here(t))
        }
        _ => None,
    }
}

pub fn install_detected(project_root: &Path, install_all: bool) -> Result<InstallSummary, String> {
    let mut reports = Vec::new();
    let mut any = false;
    for target in TARGETS {
        if !install_all && !is_detected(target) {
            continue;
        }
        if let Some(report) = install_target(target, project_root)? {
            if report.touched() || !report.notes.is_empty() {
                any = true;
                reports.push(report);
            }
        }
    }
    // --yes fallback: configure Claude + Cursor when nothing was detected (CG parity).
    if !any && install_all {
        for target in ["claude", "cursor"] {
            if let Some(report) = install_target(target, project_root)? {
                reports.push(report);
            }
        }
    }
    Ok(InstallSummary { reports })
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct AgentTargetStatus {
    pub id: String,
    pub display_name: String,
    pub bin: String,
    pub detected: bool,
    pub cli_available: bool,
    /// Backward-compatible alias for `cli_available`.
    pub cli_on_path: bool,
    pub app_installed: bool,
    pub runnable: bool,
    pub cli_installable: bool,
    pub configured: bool,
    pub config_paths: Vec<String>,
    pub panel: Option<bool>,
}

pub fn agent_status(project_root: &Path) -> Result<Vec<AgentTargetStatus>, String> {
    TARGETS
        .iter()
        .map(|&id| target_status(id, project_root))
        .collect()
}

fn target_status(id: &str, project_root: &Path) -> Result<AgentTargetStatus, String> {
    let (configured, paths) = is_ax_configured(id, project_root)?;
    let cli_available = detect_cli_available(id);
    let app_installed = app_present(id);
    let entry = catalog_entry(id);
    Ok(AgentTargetStatus {
        id: id.to_string(),
        display_name: display_name(id).to_string(),
        bin: entry
            .map(|e| e.bin.to_string())
            .unwrap_or_else(|| id.to_string()),
        detected: cli_available || app_installed,
        cli_available,
        cli_on_path: cli_available,
        app_installed,
        runnable: entry.map(|e| e.runnable).unwrap_or(false),
        cli_installable: cli_installable(id),
        configured,
        config_paths: paths,
        panel: panel_status(id),
    })
}

/// Enriched catalog entries for the agent terminal UI.
pub fn catalog_with_status(project_root: &Path) -> Result<Vec<AgentTargetStatus>, String> {
    agent_status(project_root)
}

/// One agent's ax MCP entry, read from its config files only.
#[derive(Debug, Clone, serde::Serialize)]
pub struct McpConfigStatus {
    pub id: String,
    /// The config has an ax MCP server that runs the ax agents resolve to.
    pub configured: bool,
    pub config_paths: Vec<String>,
}

/// Which agents have an ax MCP server configured. Reads config files only: no agent
/// CLI is started and nothing is written (`doctor --capabilities`).
pub fn mcp_config_status(project_root: &Path) -> Vec<McpConfigStatus> {
    TARGETS
        .iter()
        .filter(|id| **id != "jetbrains")
        .filter_map(|id| {
            is_ax_configured(id, project_root)
                .ok()
                .map(|(configured, config_paths)| McpConfigStatus {
                    id: (*id).to_string(),
                    configured,
                    config_paths,
                })
        })
        .collect()
}

pub fn install_targets(project_root: &Path, selected: &[String]) -> Result<InstallSummary, String> {
    let mut reports = Vec::new();
    for target in selected {
        let id = target.trim().to_ascii_lowercase();
        if id.is_empty() {
            continue;
        }
        if let Some(report) = install_target(&id, project_root)? {
            reports.push(report);
        }
    }
    Ok(InstallSummary { reports })
}

pub fn uninstall_targets(
    project_root: &Path,
    selected: &[String],
) -> Result<Vec<TargetReport>, String> {
    let mut reports = Vec::new();
    for target in selected {
        let id = target.trim().to_ascii_lowercase();
        if id.is_empty() {
            continue;
        }
        if let Some(report) = uninstall_target(&id, project_root)? {
            reports.push(report);
        }
    }
    Ok(reports)
}

fn is_ax_configured(target: &str, project_root: &Path) -> Result<(bool, Vec<String>), String> {
    let home = home_dir()?;
    let bin = ax_bin();
    let paths: Vec<PathBuf> = match target {
        "cursor" => vec![home.join(".cursor").join("mcp.json")],
        "claude" => vec![home.join(".claude.json"), project_root.join(".mcp.json")],
        "codex" => vec![home.join(".codex").join("config.toml")],
        "opencode" => vec![opencode_config_path()?],
        "gemini" => vec![home.join(".gemini").join("settings.json")],
        "antigravity" => vec![antigravity_mcp_path()?],
        "kiro" => vec![home.join(".kiro").join("settings").join("mcp.json")],
        "hermes" => vec![hermes_config_path()?],
        "vscode" => vec![vscode_mcp_path(project_root)],
        "windsurf" => vec![windsurf_mcp_path()?],
        "zed" => vec![zed_settings_path()?],
        "continue" => vec![continue_mcp_path(project_root), continue_global_mcp_path()?],
        "jetbrains" => {
            let jars: Vec<PathBuf> = command_center::jetbrains_dirs_here()
                .iter()
                .map(|d| d.join("plugins").join(command_center::JETBRAINS_JAR))
                .filter(|p| p.is_file())
                .collect();
            let str_paths = jars
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            return Ok((!jars.is_empty(), str_paths));
        }
        _ => return Ok((false, Vec::new())),
    };
    let str_paths: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let configured = paths.iter().any(|p| config_has_ax(p, &bin, project_root));
    Ok((configured, str_paths))
}

fn config_has_ax(path: &Path, bin: &str, project_root: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let content = fs::read_to_string(path).unwrap_or_default();
    if path.extension().and_then(|e| e.to_str()) == Some("toml") {
        return content.contains("[mcp_servers.ax]") && content.contains(bin);
    }
    if path.extension().and_then(|e| e.to_str()) == Some("yaml") {
        return content.contains("mcp_servers:")
            && content.contains("  ax:")
            && content.contains(bin);
    }
    // Zed / VS Code settings files may contain JSONC comments — strip before parsing.
    let val = read_json_lenient(path).unwrap_or_default();
    if val.get("mcpServers").and_then(|v| v.get("ax")).is_some() {
        return val
            .get("mcpServers")
            .and_then(|v| v.get("ax"))
            .and_then(|e| e.get("command"))
            .and_then(|c| c.as_str())
            .map(|c| c.contains(bin) || bin.ends_with(c))
            .unwrap_or(true);
    }
    if val.get("mcp").and_then(|v| v.get("ax")).is_some() {
        return true;
    }
    // VS Code `.vscode/mcp.json` root key.
    if val.get("servers").and_then(|v| v.get("ax")).is_some() {
        return true;
    }
    // Zed `settings.json` root key.
    if val
        .get("context_servers")
        .and_then(|v| v.get("ax"))
        .is_some()
    {
        return true;
    }
    // Continue `.continue/mcpServers/ax.json` — single-server file (name + command).
    if val.get("name").and_then(|n| n.as_str()) == Some("ax")
        && val
            .get("command")
            .and_then(|c| c.as_str())
            .map(|c| c.contains(bin) || bin.ends_with(c) || c == "ax")
            .unwrap_or(false)
    {
        return true;
    }
    let _ = project_root;
    false
}

pub fn uninstall_all(project_root: &Path) -> Result<Vec<TargetReport>, String> {
    let mut reports = Vec::new();
    for target in TARGETS {
        if let Some(report) = uninstall_target(target, project_root)? {
            reports.push(report);
        }
    }
    Ok(reports)
}

fn install_target(target: &str, project_root: &Path) -> Result<Option<TargetReport>, String> {
    let mut report = match target {
        "cursor" => install_cursor_mcp(project_root)?,
        "claude" => install_claude_mcp(project_root)?,
        "codex" => install_codex_mcp(project_root)?,
        "opencode" => install_opencode_mcp(project_root)?,
        "hermes" => install_hermes_mcp(project_root)?,
        "gemini" => install_gemini_mcp(project_root)?,
        "antigravity" => install_antigravity_mcp(project_root)?,
        "kiro" => install_kiro_mcp(project_root)?,
        "vscode" => install_vscode_mcp(project_root)?,
        // Opt-in only (not in TARGETS, never detected): T-008.
        "vscode-user" => install_vscode_user_mcp(&home_dir()?)?,
        "windsurf" => install_windsurf_mcp(project_root)?,
        "zed" => install_zed_mcp(project_root)?,
        "continue" => install_continue_mcp(project_root)?,
        "jetbrains" => install_jetbrains()?,
        _ => return Ok(None),
    };
    if report.touched() {
        if let Some(note) = crate::ax_command::current().note() {
            report.note(note);
        }
    }
    match target {
        "zed" => install_zed_task(&mut report)?,
        t => {
            if let Some(note) = command_center::install_vscode_panel_here(t, report.display_name) {
                report.note(note);
            }
        }
    }
    Ok(Some(report))
}

fn uninstall_target(target: &str, project_root: &Path) -> Result<Option<TargetReport>, String> {
    let report = match target {
        "cursor" => uninstall_cursor_mcp()?,
        "claude" => uninstall_claude_mcp(project_root)?,
        "codex" => uninstall_codex_mcp()?,
        "opencode" => uninstall_opencode_mcp()?,
        "hermes" => uninstall_hermes_mcp()?,
        "gemini" => uninstall_gemini_mcp()?,
        "antigravity" => uninstall_antigravity_mcp()?,
        "kiro" => uninstall_kiro_mcp()?,
        "vscode" => uninstall_vscode_mcp()?,
        "vscode-user" => uninstall_vscode_user_mcp(&home_dir()?)?,
        "windsurf" => uninstall_windsurf_mcp()?,
        "zed" => uninstall_zed_mcp()?,
        "continue" => uninstall_continue_mcp()?,
        "jetbrains" => uninstall_jetbrains()?,
        _ => return Ok(None),
    };
    let mut report = report;
    match target {
        "zed" => uninstall_zed_task(&mut report)?,
        t => {
            if let Some(note) = command_center::uninstall_vscode_panel_here(t) {
                report.note(note);
            }
        }
    }
    Ok(Some(report))
}

fn ax_bin() -> String {
    crate::ax_command::current().path
}

/// VS Code / Cursor lineage — resolved per open workspace.
const VS_WORKSPACE: &str = "${workspaceFolder}";

/// Claude Code injects this when spawning MCP servers.
const CLAUDE_WORKSPACE: &str = "${CLAUDE_PROJECT_DIR:-.}";

/// Agents that set MCP process cwd to the active workspace.
const PROCESS_CWD: &str = ".";

/// Workspace path token for MCP `--path` / `cwd` (never a fixed install-time directory).
fn mcp_path_token(target: &str) -> &'static str {
    match target {
        "claude" => CLAUDE_WORKSPACE,
        // VS Code expands ${workspaceFolder} in workspace-local `.vscode/mcp.json`.
        "vscode" => VS_WORKSPACE,
        // User-global configs (Cursor, Windsurf, …) spawn with the open workspace as process
        // cwd but do not expand ${workspaceFolder} in args — use "." so ax walks up from cwd.
        "codex" | "hermes" | "continue" | "cursor" | "windsurf" | "kiro" | "gemini"
        | "antigravity" | "opencode" | "zed" => PROCESS_CWD,
        _ => PROCESS_CWD,
    }
}

fn mcp_serve_args(path_token: &str) -> Vec<String> {
    vec![
        "serve".to_string(),
        "--mcp".to_string(),
        "--path".to_string(),
        path_token.to_string(),
    ]
}

/// Deliberately writes no `env` block.
///
/// Earlier plans considered pinning `AX_MCP_TOOLS` here so agents could see the
/// graph tools. That is now the code default (`tool_filter::CORE_TOOLS`), so
/// baking it into every IDE config would freeze today's tool list into files ax
/// does not own and cannot migrate. Users who want the opt-in ops tools set
/// `AX_MCP_TOOLS` themselves.
fn mcp_config_entry(target: &str) -> Value {
    let path_token = mcp_path_token(target);
    serde_json::json!({
        "command": ax_bin(),
        "args": mcp_serve_args(path_token),
        "cwd": path_token,
    })
}

fn antigravity_mcp_entry() -> Value {
    mcp_config_entry("antigravity")
}

fn replace_toml_section(content: &str, section: &str, block: &str) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let mut out = Vec::new();
    let mut skip = false;
    for line in lines {
        if line.trim() == section {
            skip = true;
            continue;
        }
        if skip {
            if line.starts_with('[') {
                skip = false;
                out.push(line);
            }
            continue;
        }
        out.push(line);
    }
    let mut result = out.join("\n");
    if !result.is_empty() && !result.ends_with('\n') {
        result.push('\n');
    }
    result.push_str(block);
    result
}

fn codex_ax_block(bin: &str) -> String {
    // Values go through the TOML encoder: a Windows path such as
    // `C:\Users\...` inside a hand-quoted basic string reads `\U` as an
    // escape and makes the whole config.toml unparsable.
    let quote = |value: &str| toml::Value::String(value.to_string()).to_string();
    let bin = quote(bin);
    let path = quote(mcp_path_token("codex"));
    format!(
        "[mcp_servers.ax]\ncommand = {bin}\nargs = [\"serve\", \"--mcp\", \"--path\", {path}]\ncwd = {path}\n",
    )
}

#[cfg(test)]
fn hermes_ax_block(bin: &str) -> String {
    crate::hermes_yaml::ax_entry(bin, mcp_path_token("hermes"), 0)
}

fn home_dir() -> Result<PathBuf, String> {
    ax_utils::paths::home_dir().ok_or_else(|| "no home dir".to_string())
}

/// Reads an IDE config file for a read-modify-write. A missing or empty file
/// is `{}`. A file that does not parse, or whose root is not an object, is an
/// error naming the file, so the caller leaves it untouched instead of
/// replacing it. `.jsonc` files also accept comments and trailing commas.
/// Claude's `settings.json` read for a read-modify-write (see [`read_json`]).
pub(crate) fn read_settings_json(path: &Path) -> Result<Value, String> {
    read_json(path)
}

/// Write Claude's `settings.json` (see [`write_json_action`]).
pub(crate) fn write_settings_json(path: &Path, value: &Value) -> Result<FileAction, String> {
    write_json_action(path, value)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let jsonc = path.extension().and_then(|e| e.to_str()) == Some("jsonc");
    read_json_file(path, jsonc)
}

/// Like [`read_json`], but always accepts JSONC (comments and trailing
/// commas), for Zed and VS Code settings files.
fn read_json_lenient(path: &Path) -> Result<Value, String> {
    read_json_file(path, true)
}

fn read_json_file(path: &Path, jsonc: bool) -> Result<Value, String> {
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(serde_json::json!({})),
        Err(e) => {
            return Err(format!(
                "cannot read {}: {e}; left unchanged",
                path.display()
            ))
        }
    };
    let content = content.strip_prefix('\u{feff}').unwrap_or(&content);
    if content.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    let parsed = match serde_json::from_str::<Value>(content) {
        Ok(v) => Ok(v),
        Err(e) if jsonc => serde_json::from_str::<Value>(&strip_jsonc(content)).map_err(|_| e),
        Err(e) => Err(e),
    };
    match parsed {
        Ok(Value::Object(map)) => Ok(Value::Object(map)),
        Ok(Value::Null) => Ok(serde_json::json!({})),
        Ok(_) => Err(format!(
            "{} does not hold a JSON object; left unchanged",
            path.display()
        )),
        Err(e) => Err(format!(
            "{} is not valid JSON ({e}); left unchanged",
            path.display()
        )),
    }
}

/// The object under `key` in `config` (created when missing or null). Any
/// other value is an error naming the file, instead of a panic on indexing.
fn object_entry<'a>(
    config: &'a mut Value,
    key: &str,
    path: &Path,
) -> Result<&'a mut serde_json::Map<String, Value>, String> {
    let not_object = || {
        format!(
            "{}: \"{key}\" is not a JSON object; left unchanged",
            path.display()
        )
    };
    let root = config.as_object_mut().ok_or_else(not_object)?;
    let slot = root
        .entry(key.to_string())
        .or_insert_with(|| serde_json::json!({}));
    if slot.is_null() {
        *slot = serde_json::json!({});
    }
    slot.as_object_mut().ok_or_else(not_object)
}

fn json_equal(a: &Value, b: &Value) -> bool {
    serde_json::to_string(a).ok() == serde_json::to_string(b).ok()
}

fn write_json_action(path: &Path, value: &Value) -> Result<FileAction, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let existed = path.exists();
    if existed && read_json_lenient(path).is_ok_and(|before| json_equal(&before, value)) {
        return Ok(FileAction::Unchanged);
    }
    if existed {
        refuse_jsonc_rewrite(path)?;
    }
    let body = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    ax_utils::atomic_write(path, body.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(if existed {
        FileAction::Updated
    } else {
        FileAction::Created
    })
}

/// Rewriting a JSONC file as JSON would drop its comments, so a file that is
/// only valid as JSONC (comments or trailing commas) is left byte-for-byte
/// unchanged, with an error naming it.
fn refuse_jsonc_rewrite(path: &Path) -> Result<(), String> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Ok(());
    };
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    if text.trim().is_empty() || serde_json::from_str::<Value>(text).is_ok() {
        return Ok(());
    }
    Err(format!(
        "{} has comments or trailing commas, which a rewrite would drop; left unchanged. \
         Add the ax entry by hand, or remove them and run ax install again.",
        path.display()
    ))
}

fn upsert_mcp_servers(path: &Path, target: &str) -> Result<FileAction, String> {
    let mut config = read_json(path)?;
    object_entry(&mut config, "mcpServers", path)?.insert("ax".into(), mcp_config_entry(target));
    write_json_action(path, &config)
}

fn remove_mcp_servers(path: &Path) -> Result<Option<FileAction>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let mut config = read_json(path)?;
    let had = config.get("mcpServers").and_then(|v| v.get("ax")).is_some();
    if !had {
        return Ok(None);
    }
    if let Some(servers) = config.get_mut("mcpServers").and_then(|v| v.as_object_mut()) {
        servers.remove("ax");
    }
    Ok(Some(write_json_action(path, &config)?))
}

/// Register `ax read-guard` (see `hooks`). A hooks file we cannot parse is
/// reported and left alone instead of failing the whole target.
fn install_read_guard(report: &mut TargetReport, path: PathBuf, ide: GuardIde) {
    match hooks::install_file(&path, ide, &ax_bin()) {
        Ok(action) => report.push_file(path, action),
        Err(e) => report.note(format!("Read-guard hook not installed: {e}")),
    }
}

fn uninstall_read_guard(report: &mut TargetReport, path: PathBuf) {
    match hooks::uninstall_file(&path) {
        Ok(Some(action)) => report.push_file(path, action),
        Ok(None) => {}
        Err(e) => report.note(format!("Read-guard hook not removed: {e}")),
    }
}

fn install_cursor_mcp(_project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("cursor", display_name("cursor"));
    let path = home_dir()?.join(".cursor").join("mcp.json");
    let action = upsert_mcp_servers(&path, "cursor")?;
    report.push_file(path, action);
    install_cursor_agent_hooks(&mut report, home_dir()?.join(".cursor").join("hooks.json"));
    report.note("Restart Cursor for MCP changes to take effect.");
    Ok(report)
}

fn uninstall_cursor_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("cursor", display_name("cursor"));
    let path = home_dir()?.join(".cursor").join("mcp.json");
    if let Some(action) = remove_mcp_servers(&path)? {
        report.push_file(path, action);
    }
    let cursor_hooks = home_dir()?.join(".cursor").join("hooks.json");
    uninstall_read_guard(&mut report, cursor_hooks.clone());
    match hooks::uninstall_turn_hooks_file(&cursor_hooks) {
        Ok(Some(action)) => report.push_file(cursor_hooks, action),
        Ok(None) => {}
        Err(e) => report.note(format!("Turn memory hooks not removed: {e}")),
    }
    Ok(report)
}

fn install_claude_mcp(project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("claude", display_name("claude"));
    let home = home_dir()?;
    let global = home.join(".claude.json");
    report.push_file(global.clone(), upsert_mcp_servers(&global, "claude")?);
    let local = project_root.join(".mcp.json");
    report.push_file(local.clone(), upsert_mcp_servers(&local, "claude")?);
    install_claude_agent_hooks(&mut report, &home.join(".claude").join("settings.json"))?;
    Ok(report)
}

/// The Claude Code hooks every install gets, MCP or CLI-only: prompt hook, turn
/// memory (`turn-hook start`, `stop-hook`) and the read guard, in `settings`.
pub(crate) fn install_claude_agent_hooks(
    report: &mut TargetReport,
    settings: &Path,
) -> Result<(), String> {
    for (event, hook_subcommand) in CLAUDE_HOOKS {
        if let Some((path, action)) = install_claude_hook(settings, event, hook_subcommand)? {
            report.push_file(path, action);
        }
    }
    install_read_guard(report, settings.to_path_buf(), GuardIde::Claude);
    install_claude_statusline(report, settings);
    Ok(())
}

/// Claude Code's status line runs `ax statusline`, which records the plan's
/// limits; a status line the user had is chained, an opt-out is respected.
/// A failure is a note: the hooks above are already in place.
fn install_claude_statusline(report: &mut TargetReport, settings: &Path) {
    // The status line's state file lives next to `.claude` (`<home>/.ax`).
    let Some(config) = settings
        .parent()
        .and_then(Path::parent)
        .map(|home| home.join(".ax").join("statusline.json"))
    else {
        return;
    };
    match crate::statusline::install(settings, &config, &ax_bin()) {
        Ok(done) => {
            if done.action != FileAction::Skipped {
                report.push_file(settings.to_path_buf(), done.action);
            }
            if let Some(note) = done.note {
                report.note(note);
            }
        }
        Err(e) => report.note(format!("Claude Code status line not set: {e}")),
    }
}

/// The Cursor hooks every install gets, MCP or CLI-only: read guard and turn
/// memory (`turn-hook start|response|end`), in `hooks_file`.
pub(crate) fn install_cursor_agent_hooks(report: &mut TargetReport, hooks_file: PathBuf) {
    install_read_guard(report, hooks_file.clone(), GuardIde::Cursor);
    match hooks::install_cursor_turn_hooks_file(&hooks_file, &ax_bin()) {
        Ok(action) => report.push_file(hooks_file, action),
        Err(e) => report.note(format!("Turn memory hooks not installed: {e}")),
    }
}

fn uninstall_claude_mcp(project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("claude", display_name("claude"));
    let home = home_dir()?;
    for path in [home.join(".claude.json"), project_root.join(".mcp.json")] {
        if let Some(action) = remove_mcp_servers(&path)? {
            report.push_file(path, action);
        }
    }
    let settings = home.join(".claude").join("settings.json");
    let mut touched = false;
    for (event, hook_subcommand) in CLAUDE_HOOKS {
        touched |= remove_claude_hook(&settings, event, hook_subcommand)?;
    }
    if touched {
        report.push_file(settings.clone(), FileAction::Updated);
    }
    uninstall_read_guard(&mut report, settings);
    Ok(report)
}

/// Claude Code hooks installed by `ax install`: `(event, ax subcommand)`. `stop-hook` runs the
/// turn-end policy guard and writes the turn memory; skippable via AX_NO_STOP_HOOK=1 at hook-run time.
const CLAUDE_HOOKS: [(&str, &str); 6] = [
    ("UserPromptSubmit", "prompt-hook"),
    ("UserPromptSubmit", "turn-hook start"),
    ("Stop", "stop-hook"),
    ("SubagentStop", "stop-hook"),
    // A compacted, cleared or resumed context gets the policy bodies again.
    ("PreCompact", "context-hook"),
    ("SessionStart", "context-hook"),
];

/// Register `ax <hook_subcommand>` under `hooks.<event>` in Claude's `settings.json`.
/// A command that already runs this binary for that subcommand is left as written.
/// An ax hook for the same subcommand that points at another `ax` binary is replaced in
/// place. Other commands are never changed, even when their text mentions the subcommand.
fn install_claude_hook(
    settings_path: &Path,
    event: &str,
    hook_subcommand: &str,
) -> Result<Option<(PathBuf, FileAction)>, String> {
    let raw_bin = ax_bin();
    let bin = crate::hooks::shell_bin(&raw_bin);
    let hook_cmd = format!("{bin} {hook_subcommand}");
    let plain_cmd = format!("{raw_bin} {hook_subcommand}");
    let mut settings = read_json(settings_path)?;
    let hooks = object_entry(&mut settings, "hooks", settings_path)?;
    if hooks.get(event).is_none() {
        hooks.insert(event.to_string(), serde_json::json!([]));
    }
    let groups = hooks
        .get_mut(event)
        .and_then(|v| v.as_array_mut())
        .ok_or_else(|| format!("invalid {event}"))?;
    fn command_of(entry: &Value) -> Option<&str> {
        entry.get("command").and_then(|c| c.as_str())
    }
    let has_current = groups.iter().any(|g| {
        g.get("hooks")
            .and_then(|h| h.as_array())
            .is_some_and(|list| {
                list.iter()
                    .any(|e| command_of(e).is_some_and(|s| s == hook_cmd || s == plain_cmd))
            })
    });
    if has_current {
        return Ok(Some((settings_path.to_path_buf(), FileAction::Unchanged)));
    }
    let stale = groups
        .iter_mut()
        .filter_map(|g| g.get_mut("hooks").and_then(|h| h.as_array_mut()))
        .flatten()
        .find(|e| command_of(e).is_some_and(|s| is_ax_hook_command(s, hook_subcommand)));
    match stale {
        Some(entry) => entry["command"] = Value::String(hook_cmd),
        None => groups.push(serde_json::json!({
            "hooks": [{ "type": "command", "command": hook_cmd }]
        })),
    }
    let action = write_json_action(settings_path, &settings)?;
    Ok(Some((settings_path.to_path_buf(), action)))
}

fn remove_claude_hook(
    settings_path: &Path,
    event: &str,
    hook_subcommand: &str,
) -> Result<bool, String> {
    if !settings_path.exists() {
        return Ok(false);
    }
    let mut settings = read_json(settings_path)?;
    let Some(hooks) = settings.get_mut("hooks").and_then(|v| v.as_object_mut()) else {
        return Ok(false);
    };
    let Some(groups) = hooks.get_mut(event).and_then(|v| v.as_array_mut()) else {
        return Ok(false);
    };
    // Drop only the ax entries; a group is removed when nothing else is left in it.
    let mut changed = false;
    groups.retain_mut(|group| {
        let Some(list) = group.get_mut("hooks").and_then(|h| h.as_array_mut()) else {
            return true;
        };
        let before = list.len();
        list.retain(|e| {
            !e.get("command")
                .and_then(|c| c.as_str())
                .is_some_and(|s| is_ax_hook_command(s, hook_subcommand))
        });
        if list.len() == before {
            return true;
        }
        changed = true;
        !list.is_empty()
    });
    if !changed {
        return Ok(false);
    }
    write_json_action(settings_path, &settings)?;
    Ok(true)
}

/// Whether `command` runs an ax binary (basename `ax` or `ax.exe`, quoted or
/// not) with exactly the tokens of `hook_subcommand` and nothing else.
fn is_ax_hook_command(command: &str, hook_subcommand: &str) -> bool {
    is_hook_command_of(command, hook_subcommand, &ax_bin())
}

/// As [`is_ax_hook_command`], but the program may also be `this_bin`, the exact path
/// install writes. Without that, a hook written by a binary not named `ax` (no `ax` on
/// PATH, so the running binary is used) could never be removed again.
fn is_hook_command_of(command: &str, hook_subcommand: &str, this_bin: &str) -> bool {
    let command = command.trim();
    let (program, rest) = match command.strip_prefix('"') {
        Some(quoted) => match quoted.split_once('"') {
            Some((program, rest)) => (program, rest),
            None => return false,
        },
        None => command
            .split_once(char::is_whitespace)
            .unwrap_or((command, "")),
    };
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let is_ax = name.eq_ignore_ascii_case("ax")
        || name.eq_ignore_ascii_case("ax.exe")
        || (!this_bin.is_empty()
            && (program == this_bin
                || program == crate::hooks::shell_bin(this_bin).trim_matches('"')));
    is_ax
        && rest
            .split_whitespace()
            .eq(hook_subcommand.split_whitespace())
}

fn install_codex_mcp(_project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("codex", display_name("codex"));
    let dir = home_dir()?.join(".codex");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("config.toml");
    let action = codex_config_with_ax(&path)?;
    report.push_file(path, action);
    install_read_guard(&mut report, dir.join("hooks.json"), GuardIde::Codex);
    report.note("Codex skips new hooks until trusted: run /hooks once in Codex to approve the ax read-guard hook.");
    Ok(report)
}

/// Puts ax's `[mcp_servers.ax]` section into Codex's `config.toml`. The rest
/// of the file is the owner's and stays as it is; a file that cannot be read
/// is an error, never an empty file to start from.
fn codex_config_with_ax(path: &Path) -> Result<FileAction, String> {
    let content = read_text_for_edit(path)?;
    let block = codex_ax_block(&ax_bin());
    let out = replace_toml_section(&content, "[mcp_servers.ax]", &block);
    write_text_action(path, &out)
}

fn uninstall_codex_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("codex", display_name("codex"));
    uninstall_read_guard(&mut report, home_dir()?.join(".codex").join("hooks.json"));
    let path = home_dir()?.join(".codex").join("config.toml");
    if let Some(action) = codex_config_without_ax(&path)? {
        report.push_file(path, action);
    }
    Ok(report)
}

/// Takes ax's section out of Codex's `config.toml`. `None` when the file is
/// missing, cannot be read, or has no such section: it is not written then.
fn codex_config_without_ax(path: &Path) -> Result<Option<FileAction>, String> {
    // Read once: what is written back comes from the text that was checked.
    let Ok(content) = crate::whole_file::read_whole(path) else {
        return Ok(None);
    };
    if !content.contains("[mcp_servers.ax]") {
        return Ok(None);
    }
    let lines: Vec<&str> = content.lines().collect();
    let mut out = Vec::new();
    let mut skip = false;
    for line in lines {
        if line.trim() == "[mcp_servers.ax]" {
            skip = true;
            continue;
        }
        if skip {
            if line.starts_with('[') {
                skip = false;
                out.push(line);
            }
            continue;
        }
        out.push(line);
    }
    let new_content = out.join("\n") + "\n";
    write_text_action(path, &new_content).map(Some)
}

/// Writes a text config in one step (see [`crate::whole_file`]).
fn write_text_action(path: &Path, content: &str) -> Result<FileAction, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let existed = path.exists();
    if existed {
        let old = fs::read_to_string(path).unwrap_or_default();
        if old == content {
            return Ok(FileAction::Unchanged);
        }
    }
    crate::whole_file::write_whole(path, content.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(if existed {
        FileAction::Updated
    } else {
        FileAction::Created
    })
}

fn opencode_config_dir() -> Result<PathBuf, String> {
    let xdg = match std::env::var("XDG_CONFIG_HOME") {
        Ok(s) if !s.trim().is_empty() => PathBuf::from(s),
        _ => home_dir()?.join(".config"),
    };
    Ok(xdg.join("opencode"))
}

fn opencode_config_path() -> Result<PathBuf, String> {
    let dir = opencode_config_dir()?;
    let jsonc = dir.join("opencode.jsonc");
    let json = dir.join("opencode.json");
    if jsonc.exists() {
        Ok(jsonc)
    } else if json.exists() {
        Ok(json)
    } else {
        Ok(jsonc)
    }
}

fn install_opencode_mcp(_project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("opencode", display_name("opencode"));
    let path = opencode_config_path()?;
    let bin = ax_bin();
    let path_token = mcp_path_token("opencode");
    let mut config = read_json(&path)?;
    let args: Vec<String> = std::iter::once(bin)
        .chain(mcp_serve_args(path_token))
        .collect();
    object_entry(&mut config, "mcp", &path)?.insert(
        "ax".into(),
        serde_json::json!({
            "type": "local",
            "command": args,
            "enabled": true,
            "cwd": path_token,
        }),
    );
    report.push_file(path.clone(), write_json_action(&path, &config)?);
    if let Ok(app_data) = std::env::var("APPDATA") {
        let legacy = PathBuf::from(app_data)
            .join("opencode")
            .join("opencode.jsonc");
        if legacy.exists() && legacy != path {
            let mut legacy_cfg = match read_json(&legacy) {
                Ok(v) => v,
                Err(e) => {
                    report.note(format!("Old ax entry not removed: {e}"));
                    return Ok(report);
                }
            };
            if legacy_cfg.get("mcp").and_then(|v| v.get("ax")).is_some() {
                if let Some(mcp) = legacy_cfg.get_mut("mcp").and_then(|v| v.as_object_mut()) {
                    mcp.remove("ax");
                    report.push_file(legacy.clone(), write_json_action(&legacy, &legacy_cfg)?);
                }
            }
        }
    }
    Ok(report)
}

fn uninstall_opencode_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("opencode", display_name("opencode"));
    let path = opencode_config_path()?;
    if path.exists() {
        let mut config = read_json(&path)?;
        if config.get("mcp").and_then(|v| v.get("ax")).is_some() {
            if let Some(mcp) = config.get_mut("mcp").and_then(|v| v.as_object_mut()) {
                mcp.remove("ax");
                report.push_file(path.clone(), write_json_action(&path, &config)?);
            }
        }
    }
    Ok(report)
}

fn install_gemini_mcp(_project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("gemini", display_name("gemini"));
    let dir = home_dir()?.join(".gemini");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("settings.json");
    report.push_file(path.clone(), upsert_mcp_servers(&path, "gemini")?);
    install_read_guard(&mut report, path, GuardIde::Gemini);
    report.note("Restart Gemini CLI for MCP changes to take effect.");
    Ok(report)
}

fn uninstall_gemini_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("gemini", display_name("gemini"));
    let path = home_dir()?.join(".gemini").join("settings.json");
    if let Some(action) = remove_mcp_servers(&path)? {
        report.push_file(path.clone(), action);
    }
    uninstall_read_guard(&mut report, path);
    Ok(report)
}

fn antigravity_mcp_path() -> Result<PathBuf, String> {
    let unified_dir = home_dir()?.join(".gemini").join("config");
    let unified = unified_dir.join("mcp_config.json");
    let marker = unified_dir.join(".migrated");
    let legacy = home_dir()?
        .join(".gemini")
        .join("antigravity")
        .join("mcp_config.json");
    if marker.exists() || unified.exists() {
        Ok(unified)
    } else {
        Ok(legacy)
    }
}

fn install_antigravity_mcp(_project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("antigravity", display_name("antigravity"));
    let path = antigravity_mcp_path()?;
    let mut config = read_json(&path)?;
    object_entry(&mut config, "mcpServers", &path)?.insert("ax".into(), antigravity_mcp_entry());
    report.push_file(path.clone(), write_json_action(&path, &config)?);
    report.note("Restart Antigravity for MCP changes to take effect.");
    Ok(report)
}

fn uninstall_antigravity_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("antigravity", display_name("antigravity"));
    for path in [
        home_dir()?
            .join(".gemini")
            .join("config")
            .join("mcp_config.json"),
        home_dir()?
            .join(".gemini")
            .join("antigravity")
            .join("mcp_config.json"),
    ] {
        if let Some(action) = remove_mcp_servers(&path)? {
            report.push_file(path, action);
        }
    }
    Ok(report)
}

fn install_kiro_mcp(_project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("kiro", display_name("kiro"));
    let path = home_dir()?.join(".kiro").join("settings").join("mcp.json");
    report.push_file(path.clone(), upsert_mcp_servers(&path, "kiro")?);
    Ok(report)
}

fn uninstall_kiro_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("kiro", display_name("kiro"));
    let path = home_dir()?.join(".kiro").join("settings").join("mcp.json");
    if let Some(action) = remove_mcp_servers(&path)? {
        report.push_file(path, action);
    }
    Ok(report)
}

/// VS Code writes MCP config under the workspace-local `.vscode/mcp.json`,
/// using root key `servers` (not `mcpServers`) with a required `type` field.
fn vscode_mcp_path(project_root: &Path) -> PathBuf {
    project_root.join(".vscode").join("mcp.json")
}

fn vscode_mcp_entry() -> Value {
    let path_token = mcp_path_token("vscode");
    serde_json::json!({
        "type": "stdio",
        "command": ax_bin(),
        "args": mcp_serve_args(path_token),
        "cwd": path_token,
    })
}

fn install_vscode_lineage_mcp(
    target: &'static str,
    project_root: &Path,
    note: &str,
) -> Result<TargetReport, String> {
    let mut report = TargetReport::new(target, display_name(target));
    let path = vscode_mcp_path(project_root);
    let mut config = read_json_lenient(&path)?;
    object_entry(&mut config, "servers", &path)?.insert("ax".into(), vscode_mcp_entry());
    report.push_file(path.clone(), write_json_action(&path, &config)?);
    report.note(note);
    Ok(report)
}

fn install_vscode_mcp(project_root: &Path) -> Result<TargetReport, String> {
    let mut report = install_vscode_lineage_mcp(
        "vscode",
        project_root,
        "Reload the VS Code window and set Copilot Chat to Agent mode for MCP tools.",
    )?;
    // Copilot in VS Code reads agent hooks from Claude's user settings (same
    // format): the read guard and the turn hooks that record every turn.
    install_claude_agent_hooks(
        &mut report,
        &home_dir()?.join(".claude").join("settings.json"),
    )?;
    // The Copilot CLI reads its own hook folder.
    if let Some(action) = install_copilot_cli_hooks(&copilot_hooks_file()?)? {
        report.push_file(copilot_hooks_file()?, action);
    }
    // The Copilot CLI and the VS Code Agents window read their MCP servers
    // from `~/.copilot/mcp-config.json`, not from `.vscode/mcp.json` (F-008).
    let copilot_mcp = copilot_mcp_config_file()?;
    match install_copilot_cli_mcp(&copilot_mcp) {
        Ok(installed) => {
            if let Some(backup) = &installed.backup {
                report.note(format!(
                    "The previous {} is kept as {}.",
                    copilot_mcp.display(),
                    backup.display()
                ));
            }
            report.push_file(copilot_mcp, installed.action);
        }
        Err(e) => report.note(format!("Copilot CLI MCP server not registered: {e}")),
    }
    // T-008: Copilot's own instructions folder says how ax is used, also in a
    // chat without a workspace.
    match install_copilot_instructions(&copilot_instructions_file()?) {
        Ok(Some(action)) => report.push_file(copilot_instructions_file()?, action),
        Ok(None) => {}
        Err(e) => report.note(e),
    }
    if !report_has_user_mcp() {
        report.note(
            "For Copilot chats without a workspace, `ax install --target vscode-user` adds ax to the VS Code user mcp.json too.",
        );
    }
    Ok(report)
}

/// Whether the VS Code user `mcp.json` already names ax.
fn report_has_user_mcp() -> bool {
    home_dir()
        .ok()
        .and_then(|home| vscode_user_mcp_paths(&home).into_iter().next())
        .and_then(|path| read_json_lenient(&path).ok())
        .is_some_and(|config| config.get("servers").and_then(|s| s.get("ax")).is_some())
}

/// The marker of the instructions file ax writes for Copilot; a file without
/// it is the user's and is never written over.
const COPILOT_INSTRUCTIONS_MARKER: &str = "<!-- ax:copilot-instructions";

/// `~/.copilot/instructions/ax.instructions.md` (`$COPILOT_HOME` when set).
fn copilot_instructions_file() -> Result<PathBuf, String> {
    Ok(copilot_home()?
        .join("instructions")
        .join("ax.instructions.md"))
}

/// The text of ax's Copilot instructions file (T-008, F-028, F-033).
fn copilot_instructions_text() -> String {
    format!(
        r#"---
applyTo: "**"
---
{COPILOT_INSTRUCTIONS_MARKER} v1: written by ax install; ax writes it again. Remove the marker line to keep your own version. -->
# ax

- Start every turn with `ax_preflight`. Without a workspace it still answers with your global and personal policy and memories, marked as having no project.
- When the ax MCP tools are not available, use the CLI: `ax preflight`, `ax explore`, `ax recall --cue`, `ax remember --trigger`, `ax policy guard <path>`.
- Policy lives in ax. Make a new rule, skill or agent with `ax_policy_capture` (kind rule, skill or agent; scope project, private_user or company) or in AX Admin, never as a file in `.github/`, `~/.copilot/agents`, `~/.agents/skills` or another IDE folder. ax generates those files from its own copy.
- Memory lives in ax: use `ax_remember` and `ax_recall`, not `store_memory`, `vote_memory` or `/memories`. Bring old Copilot memories in with `ax intel import-host --from vscode-copilot`.
"#
    )
}

/// Writes ax's Copilot instructions file unless a hand-written file is there.
fn install_copilot_instructions(path: &Path) -> Result<Option<FileAction>, String> {
    let text = copilot_instructions_text();
    match fs::read_to_string(path) {
        Ok(existing) if existing == text => return Ok(None),
        Ok(existing) if !existing.contains(COPILOT_INSTRUCTIONS_MARKER) => {
            return Err(format!(
                "{} is your own file; ax leaves it as it is.",
                path.display()
            ));
        }
        _ => {}
    }
    let existed = path.exists();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(if existed {
        FileAction::Updated
    } else {
        FileAction::Created
    }))
}

/// Removes ax's Copilot instructions file; a hand-written one stays.
fn uninstall_copilot_instructions(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| text.contains(COPILOT_INSTRUCTIONS_MARKER))
        && fs::remove_file(path).is_ok()
}

/// The VS Code user folders' `mcp.json` (stable first, then Insiders) that
/// exist under `home`; the stable one when none exists yet.
fn vscode_user_mcp_paths(home: &Path) -> Vec<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
    };
    let all: Vec<PathBuf> = ["Code", "Code - Insiders"]
        .iter()
        .map(|app| base.join(app).join("User").join("mcp.json"))
        .collect();
    let existing: Vec<PathBuf> = all
        .iter()
        .filter(|p| p.parent().is_some_and(Path::is_dir))
        .cloned()
        .collect();
    if existing.is_empty() {
        all.into_iter().take(1).collect()
    } else {
        existing
    }
}

/// The `ax` entry of the VS Code user `mcp.json`: no `--path` and no `cwd`,
/// so a chat without a workspace starts ax too (projectless preflight).
fn vscode_user_mcp_entry() -> Value {
    serde_json::json!({
        "type": "stdio",
        "command": ax_bin(),
        "args": ["serve", "--mcp"],
    })
}

/// Copies `path` next to itself as `<name>.ax-backup-<seconds>`.
fn backup_beside(path: &Path) -> Result<PathBuf, String> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "mcp.json".into());
    let copy = path.with_file_name(format!("{name}.ax-backup-{secs}"));
    fs::copy(path, &copy).map_err(|e| format!("cannot back up {}: {e}", path.display()))?;
    Ok(copy)
}

/// `ax install --target vscode-user` (T-008): ax in the VS Code user
/// `mcp.json`, for Copilot chats without a workspace. Opt-in: this target is
/// never detected or installed by `--all`. The user's other servers stay; a
/// changed file is backed up first.
fn install_vscode_user_mcp(home: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("vscode-user", display_name("vscode-user"));
    for path in vscode_user_mcp_paths(home) {
        let mut config = read_json_lenient(&path)?;
        let before = config.clone();
        object_entry(&mut config, "servers", &path)?.insert("ax".into(), vscode_user_mcp_entry());
        if path.exists() && !json_equal(&before, &config) {
            refuse_jsonc_rewrite(&path)?;
            let copy = backup_beside(&path)?;
            report.note(format!(
                "The previous {} is kept as {}.",
                path.display(),
                copy.display()
            ));
        }
        report.push_file(path.clone(), write_json_action(&path, &config)?);
    }
    report.note("Reload VS Code. A Copilot chat without a workspace now gets ax's global and personal policy and memories.");
    Ok(report)
}

fn uninstall_vscode_user_mcp(home: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("vscode-user", display_name("vscode-user"));
    for path in vscode_user_mcp_paths(home) {
        if !path.exists() {
            continue;
        }
        let mut config = read_json_lenient(&path)?;
        let removed = config
            .get_mut("servers")
            .and_then(Value::as_object_mut)
            .is_some_and(|servers| servers.remove("ax").is_some());
        if removed {
            backup_beside(&path)?;
            report.push_file(path.clone(), write_json_action(&path, &config)?);
        }
    }
    Ok(report)
}

/// After an upgrade: the agent hooks ax installed before are written again for
/// this binary and this version's hook contract (Claude Code and Copilot in
/// VS Code through `~/.claude/settings.json`, the Copilot CLI through its hook
/// file). Hooks that were never installed are not added.
pub fn refresh_agent_hooks() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("claude", display_name("claude"));
    let settings = home_dir()?.join(".claude").join("settings.json");
    let installed = fs::read_to_string(&settings)
        .map(|text| text.contains("turn-hook start") || text.contains("stop-hook"))
        .unwrap_or(false);
    if installed {
        install_claude_agent_hooks(&mut report, &settings)?;
    }
    let copilot = copilot_hooks_file()?;
    if copilot.exists() {
        if let Some(action) = install_copilot_cli_hooks(&copilot)? {
            report.push_file(copilot, action);
        }
    }
    Ok(report)
}

/// Whether another file in the Copilot hook folder already runs ax turns
/// (a hand-written `ax turn begin` script, for example).
fn other_copilot_turn_hooks(ours: &Path) -> bool {
    let Some(dir) = ours.parent() else {
        return false;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        path != ours
            && path.extension().is_some_and(|e| e == "json")
            && fs::read_to_string(&path).is_ok_and(|text| {
                text.contains("ax-turn")
                    || text.contains("turn begin")
                    || text.contains("turn-hook")
            })
    })
}

/// The Copilot CLI's own folder: `$COPILOT_HOME` when set, else `~/.copilot`.
fn copilot_home() -> Result<PathBuf, String> {
    Ok(
        match std::env::var_os("COPILOT_HOME").filter(|v| !v.is_empty()) {
            Some(home) => PathBuf::from(home),
            None => home_dir()?.join(".copilot"),
        },
    )
}

/// `~/.copilot/hooks/ax.json` (`$COPILOT_HOME/hooks/ax.json` when set): the
/// Copilot CLI's turn hooks and read guard. The file is ax's own.
fn copilot_hooks_file() -> Result<PathBuf, String> {
    Ok(copilot_home()?.join("hooks").join("ax.json"))
}

/// `~/.copilot/mcp-config.json` (`$COPILOT_HOME/mcp-config.json` when set):
/// the MCP servers of the Copilot CLI and of the VS Code Agents window. The
/// file is the user's; ax only adds or updates its own `ax` entry.
fn copilot_mcp_config_file() -> Result<PathBuf, String> {
    Ok(copilot_home()?.join("mcp-config.json"))
}

/// The `ax` entry of the Copilot CLI MCP config. No `--path`: a chat without
/// a workspace (the Agents window) starts the server too, and ax finds the
/// project from the process folder.
fn copilot_cli_mcp_entry() -> Value {
    serde_json::json!({
        "type": "local",
        "command": ax_bin(),
        "args": ["serve", "--mcp"],
        "tools": ["*"],
    })
}

/// What [`install_copilot_cli_mcp`] did, and where it kept the file it changed.
struct CopilotMcpInstall {
    action: FileAction,
    backup: Option<PathBuf>,
}

/// Add or update the `ax` server in the Copilot CLI MCP config. The other
/// servers and keys stay as they are; a file that is not valid JSON is left
/// untouched. Before an existing file is changed, it is copied next to itself
/// as `mcp-config.json.ax-backup-<seconds>`.
fn install_copilot_cli_mcp(path: &Path) -> Result<CopilotMcpInstall, String> {
    let mut config = read_json(path)?;
    let before = config.clone();
    object_entry(&mut config, "mcpServers", path)?.insert("ax".into(), copilot_cli_mcp_entry());
    let mut backup = None;
    if path.exists() && !json_equal(&before, &config) {
        refuse_jsonc_rewrite(path)?;
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "mcp-config.json".into());
        let copy = path.with_file_name(format!("{name}.ax-backup-{secs}"));
        fs::copy(path, &copy).map_err(|e| format!("cannot back up {}: {e}", path.display()))?;
        backup = Some(copy);
    }
    let action = write_json_action(path, &config)?;
    Ok(CopilotMcpInstall { action, backup })
}

/// The Copilot CLI hook file: `turn-hook start` on `userPromptSubmitted` and
/// `turn-hook end` on `agentStop` record every turn, `context-hook
/// preCompact` on `preCompact` notes which chat was compacted (the payload
/// names no event, so the command does), and `read-guard --ide
/// copilot-cli` on `preToolUse` points whole-file reads and symbol searches
/// to the graph (F-030). When a hook of the user's own already records turns,
/// only the read guard is written. Written only when it differs, so a second
/// install changes nothing.
fn install_copilot_cli_hooks(path: &Path) -> Result<Option<FileAction>, String> {
    let raw_bin = ax_bin();
    let bin = crate::hooks::shell_bin(&raw_bin);
    let entry = |sub: &str, timeout: u64| {
        serde_json::json!({
            "type": "command",
            "bash": format!("{bin} {sub}"),
            "powershell": format!("& '{}' {sub}", raw_bin.replace('\'', "''")),
            "timeoutSec": timeout
        })
    };
    let mut hooks = serde_json::Map::new();
    // A hook of the user's own already records turns; a second one would
    // record each turn twice.
    if !other_copilot_turn_hooks(path) {
        hooks.insert(
            "userPromptSubmitted".into(),
            serde_json::json!([entry("turn-hook start", 30)]),
        );
        hooks.insert(
            "agentStop".into(),
            serde_json::json!([entry("turn-hook end", 30)]),
        );
        // Only with the turns: the block a compacted chat gets is built from them.
        hooks.insert(
            "preCompact".into(),
            serde_json::json!([entry("context-hook preCompact", 10)]),
        );
    }
    hooks.insert(
        "preToolUse".into(),
        serde_json::json!([entry("read-guard --ide copilot-cli", 10)]),
    );
    let wanted = serde_json::json!({
        "version": 1,
        "hooks": hooks
    });
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&wanted).map_err(|e| e.to_string())?
    );
    let existed = path.exists();
    if existed && fs::read_to_string(path).ok().as_deref() == Some(text.as_str()) {
        return Ok(None);
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(if existed {
        FileAction::Updated
    } else {
        FileAction::Created
    }))
}

fn continue_mcp_path(project_root: &Path) -> PathBuf {
    project_root
        .join(".continue")
        .join("mcpServers")
        .join("ax.json")
}

fn continue_global_mcp_path() -> Result<PathBuf, String> {
    Ok(home_dir()?
        .join(".continue")
        .join("mcpServers")
        .join("ax.json"))
}

/// Continue discovers one JSON file per server under `.continue/mcpServers/`.
/// Project files use `command: "ax"` (PATH) so the file is safe to commit across machines.
fn continue_mcp_entry(use_path_bin: bool) -> Value {
    let path_token = mcp_path_token("continue");
    let command = if use_path_bin {
        "ax".to_string()
    } else {
        ax_bin()
    };
    serde_json::json!({
        "name": "ax",
        "type": "stdio",
        "command": command,
        "args": mcp_serve_args(path_token),
    })
}

fn install_continue_mcp(project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("continue", display_name("continue"));
    let project_path = continue_mcp_path(project_root);
    report.push_file(
        project_path.clone(),
        write_json_action(&project_path, &continue_mcp_entry(true))?,
    );
    let global_path = continue_global_mcp_path()?;
    report.push_file(
        global_path.clone(),
        write_json_action(&global_path, &continue_mcp_entry(false))?,
    );
    report.note("Reload Continue / the host IDE for MCP changes. Project `.continue/mcpServers/ax.json` is git-friendly for teammates.");
    Ok(report)
}

fn uninstall_continue_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("continue", display_name("continue"));
    if let Ok(cwd) = std::env::current_dir() {
        let path = continue_mcp_path(&cwd);
        if path.exists() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
            report.push_file(path, FileAction::Updated);
        }
    }
    if let Ok(global) = continue_global_mcp_path() {
        if global.exists() {
            fs::remove_file(&global).map_err(|e| e.to_string())?;
            report.push_file(global, FileAction::Updated);
        }
    }
    Ok(report)
}

fn uninstall_vscode_lineage_mcp(target: &'static str) -> Result<TargetReport, String> {
    let mut report = TargetReport::new(target, display_name(target));
    // Best-effort: workspace path unknown at uninstall time for a home-only call;
    // callers pass project_root through install/uninstall_targets for scoped removal.
    if let Ok(cwd) = std::env::current_dir() {
        let path = vscode_mcp_path(&cwd);
        if path.exists() {
            let mut config = read_json_lenient(&path)?;
            if config.get("servers").and_then(|v| v.get("ax")).is_some() {
                if let Some(servers) = config.get_mut("servers").and_then(|v| v.as_object_mut()) {
                    servers.remove("ax");
                    report.push_file(path.clone(), write_json_action(&path, &config)?);
                }
            }
        }
    }
    Ok(report)
}

fn uninstall_vscode_mcp() -> Result<TargetReport, String> {
    if let Ok(path) = copilot_hooks_file() {
        let _ = fs::remove_file(path);
    }
    let mut report = uninstall_vscode_lineage_mcp("vscode")?;
    if let Ok(path) = copilot_instructions_file() {
        if uninstall_copilot_instructions(&path) {
            report.note(format!("Removed {}.", path.display()));
        }
    }
    if let Ok(path) = copilot_mcp_config_file() {
        match remove_mcp_servers(&path) {
            Ok(Some(action)) => report.push_file(path, action),
            Ok(None) => {}
            Err(e) => report.note(format!("Copilot CLI MCP server not removed: {e}")),
        }
    }
    Ok(report)
}

/// Windsurf (Cascade) — global-only config at `~/.codeium/windsurf/mcp_config.json`,
/// same `mcpServers` shape as Cursor.
fn windsurf_config_dir() -> Option<PathBuf> {
    ax_utils::paths::home_dir().map(|h| h.join(".codeium").join("windsurf"))
}

fn windsurf_mcp_path() -> Result<PathBuf, String> {
    Ok(windsurf_config_dir()
        .ok_or("no home dir")?
        .join("mcp_config.json"))
}

fn install_windsurf_mcp(_project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("windsurf", display_name("windsurf"));
    let path = windsurf_mcp_path()?;
    report.push_file(path.clone(), upsert_mcp_servers(&path, "windsurf")?);
    install_read_guard(&mut report, windsurf_hooks_path()?, GuardIde::Windsurf);
    report.note("Refresh the MCP server list in the Cascade panel (or restart Windsurf).");
    Ok(report)
}

fn windsurf_hooks_path() -> Result<PathBuf, String> {
    Ok(windsurf_config_dir()
        .ok_or("no home dir")?
        .join("hooks.json"))
}

fn uninstall_windsurf_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("windsurf", display_name("windsurf"));
    let path = windsurf_mcp_path()?;
    if let Some(action) = remove_mcp_servers(&path)? {
        report.push_file(path, action);
    }
    uninstall_read_guard(&mut report, windsurf_hooks_path()?);
    Ok(report)
}

/// Zed — user `settings.json` under `context_servers` (not `mcpServers`);
/// manual entries require `"source": "custom"`. No documented `cwd` field.
fn zed_settings_path() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        std::env::var("APPDATA")
            .map(|a| PathBuf::from(a).join("Zed").join("settings.json"))
            .map_err(|_| "APPDATA not set".to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let base = match std::env::var("XDG_CONFIG_HOME") {
            Ok(s) if !s.trim().is_empty() => PathBuf::from(s),
            _ => home_dir()?.join(".config"),
        };
        Ok(base.join("zed").join("settings.json"))
    }
}

fn zed_context_server_entry() -> Value {
    let path_token = mcp_path_token("zed");
    serde_json::json!({
        "source": "custom",
        "command": ax_bin(),
        "args": mcp_serve_args(path_token),
        "env": {},
    })
}

fn install_zed_mcp(_project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("zed", display_name("zed"));
    let path = zed_settings_path()?;
    let mut config = read_json_lenient(&path)?;
    object_entry(&mut config, "context_servers", &path)?
        .insert("ax".into(), zed_context_server_entry());
    report.push_file(path.clone(), write_json_action(&path, &config)?);
    report.note("Reopen the Agent Panel in Zed for the new context server to connect.");
    Ok(report)
}

fn uninstall_zed_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("zed", display_name("zed"));
    let path = zed_settings_path()?;
    if path.exists() {
        let mut config = read_json_lenient(&path)?;
        if config
            .get("context_servers")
            .and_then(|v| v.get("ax"))
            .is_some()
        {
            if let Some(servers) = config
                .get_mut("context_servers")
                .and_then(|v| v.as_object_mut())
            {
                servers.remove("ax");
                report.push_file(path.clone(), write_json_action(&path, &config)?);
            }
        }
    }
    Ok(report)
}

/// Turns JSONC into JSON: drops `//` and `/* */` comments and commas that
/// come right before `}` or `]`, without touching string content. Works on
/// bytes and copies them unchanged, so non-ASCII text stays intact.
fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    // Index in `out` of a comma that may turn out to be trailing.
    let mut pending_comma: Option<usize> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            pending_comma = None;
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.extend_from_slice(&bytes[start..i.min(bytes.len())]);
        } else if bytes.get(i..i + 2) == Some(b"//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if bytes.get(i..i + 2) == Some(b"/*") {
            i += 2;
            while i < bytes.len() && bytes.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else if b == b',' {
            pending_comma = Some(out.len());
            out.push(b);
            i += 1;
        } else if b == b'}' || b == b']' {
            if let Some(at) = pending_comma.take() {
                out.remove(at);
            }
            out.push(b);
            i += 1;
        } else {
            if !b.is_ascii_whitespace() {
                pending_comma = None;
            }
            out.push(b);
            i += 1;
        }
    }
    // Only whole UTF-8 sequences were copied, so this cannot fail.
    String::from_utf8(out).unwrap_or_default()
}

fn hermes_config_path() -> Result<PathBuf, String> {
    let home = match std::env::var("HERMES_HOME") {
        Ok(s) if !s.trim().is_empty() => PathBuf::from(s),
        _ => home_dir()?.join(".hermes"),
    };
    Ok(home.join("config.yaml"))
}

fn install_hermes_mcp(_project_root: &Path) -> Result<TargetReport, String> {
    let mut report = TargetReport::new("hermes", display_name("hermes"));
    let path = hermes_config_path()?;
    let content = read_text_for_edit(&path)?;
    let out = hermes_upsert(&content, &ax_bin())
        .map_err(|e| format!("{} {e}; left unchanged", path.display()))?;
    report.push_file(path.clone(), write_text_action(&path, &out)?);
    report.note("Start a new Hermes session for MCP changes to take effect.");
    Ok(report)
}

fn uninstall_hermes_mcp() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("hermes", display_name("hermes"));
    let path = hermes_config_path()?;
    if !path.exists() {
        return Ok(report);
    }
    let content = read_text_for_edit(&path)?;
    let removed =
        hermes_remove(&content).map_err(|e| format!("{} {e}; left unchanged", path.display()))?;
    if let Some(out) = removed {
        report.push_file(path.clone(), write_text_action(&path, &out)?);
    }
    Ok(report)
}

/// The text of a config file about to be edited; missing is empty, any other
/// read error is reported so the file is not replaced.
fn read_text_for_edit(path: &Path) -> Result<String, String> {
    match crate::whole_file::read_whole(path) {
        Ok(c) => Ok(c),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!(
            "cannot read {}: {e}; left unchanged",
            path.display()
        )),
    }
}

fn hermes_upsert(content: &str, bin: &str) -> Result<String, String> {
    crate::hermes_yaml::upsert(content, bin, mcp_path_token("hermes"))
}

fn hermes_remove(content: &str) -> Result<Option<String>, String> {
    crate::hermes_yaml::remove(content)
}

fn zed_tasks_path() -> Result<PathBuf, String> {
    Ok(zed_settings_path()?.with_file_name("tasks.json"))
}

fn install_zed_task(report: &mut TargetReport) -> Result<(), String> {
    if command_center::panels_disabled() {
        return Ok(());
    }
    let path = zed_tasks_path()?;
    let url = format!("http://127.0.0.1:{}", DEFAULT_WEB_PORT);
    match zed_tasks_file_with_ax(&path, &command_center::open_url_command(&url)) {
        Ok(action) => report.push_file(path.clone(), action),
        Err(e) => {
            report.note(format!("Command Center task not added: {e}"));
            return Ok(());
        }
    }
    report.note(format!(
        "Command Center: run the task \"{}\" (task: spawn).",
        command_center::ZED_TASK_LABEL
    ));
    Ok(())
}

/// Adds the ax task to Zed's `tasks.json`. The other tasks are the owner's; a
/// file that cannot be read is an error, never an empty file to start from.
fn zed_tasks_file_with_ax(path: &Path, open_command: &str) -> Result<FileAction, String> {
    let existing = read_text_for_edit(path)?;
    let next = command_center::zed_tasks_with_ax(Some(&existing), open_command);
    write_text_action(path, &next)
}

fn uninstall_zed_task(report: &mut TargetReport) -> Result<(), String> {
    if command_center::panels_disabled() {
        return Ok(());
    }
    let path = zed_tasks_path()?;
    let Ok(existing) = crate::whole_file::read_whole(&path) else {
        return Ok(());
    };
    if let Some(next) = command_center::zed_tasks_without_ax(&existing) {
        report.push_file(path.clone(), write_text_action(&path, &next)?);
    }
    Ok(())
}

const DEFAULT_WEB_PORT: u16 = 7070;

fn install_jetbrains() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("jetbrains", display_name("jetbrains"));
    if command_center::panels_disabled() {
        return Ok(report);
    }
    let dirs = command_center::jetbrains_dirs_here();
    if dirs.is_empty() {
        report.note("No JetBrains IDE found (start it once so it creates its settings folder).");
        return Ok(report);
    }
    for (path, action) in
        command_center::install_jetbrains_plugin(&dirs, command_center::JETBRAINS_PLUGIN)?
    {
        report.push_file(path, action);
    }
    report.note("Restart the JetBrains IDE, then open the \"ax\" tool window on the right.");
    Ok(report)
}

fn uninstall_jetbrains() -> Result<TargetReport, String> {
    let mut report = TargetReport::new("jetbrains", display_name("jetbrains"));
    if command_center::panels_disabled() {
        return Ok(report);
    }
    for path in command_center::uninstall_jetbrains_plugin(&command_center::jetbrains_dirs_here())?
    {
        report.push_file(path, FileAction::Updated);
    }
    Ok(report)
}

#[cfg(test)]
mod mcp_path_tests {
    use super::*;

    #[test]
    fn global_targets_use_process_cwd_not_unexpanded_workspace_folder() {
        assert_eq!(mcp_path_token("cursor"), PROCESS_CWD);
        assert_eq!(mcp_path_token("kiro"), PROCESS_CWD);
        assert_eq!(mcp_path_token("gemini"), PROCESS_CWD);
        assert_eq!(mcp_path_token("antigravity"), PROCESS_CWD);
        assert_eq!(mcp_path_token("opencode"), PROCESS_CWD);
        assert_eq!(mcp_path_token("claude"), CLAUDE_WORKSPACE);
        assert_eq!(mcp_path_token("codex"), PROCESS_CWD);
        assert_eq!(mcp_path_token("hermes"), PROCESS_CWD);
        assert_eq!(mcp_path_token("vscode"), VS_WORKSPACE);
    }

    #[test]
    fn mcp_config_entry_never_embeds_install_cwd() {
        let entry = mcp_config_entry("cursor");
        let args = entry["args"].as_array().expect("args");
        assert_eq!(args[2], "--path");
        assert_eq!(args[3], PROCESS_CWD);
        assert_eq!(entry["cwd"], PROCESS_CWD);
        let serialized = serde_json::to_string(&entry).unwrap();
        assert!(!serialized.contains("Temp"));
        assert!(!serialized.contains("continue-smoke"));
    }

    #[test]
    fn codex_block_upserts_with_process_cwd() {
        let block = codex_ax_block("ax");
        assert!(block.contains(r#"args = ["serve", "--mcp", "--path", "."]"#));
        assert!(block.contains(r#"cwd = ".""#));
        let merged = replace_toml_section(
            "[other]\nkey = 1\n\n[mcp_servers.ax]\ncommand = \"old\"\n",
            "[mcp_servers.ax]",
            &block,
        );
        assert!(merged.contains("command = \"ax\""));
        assert!(!merged.contains("command = \"old\""));
    }

    #[test]
    fn codex_block_is_valid_toml_for_a_windows_path() {
        for bin in [
            r"C:\Users\gary\AppData\Local\ax\bin\ax.exe",
            r#"/opt/odd "dir"/ax"#,
        ] {
            let block = codex_ax_block(bin);
            let parsed: toml::Table =
                toml::from_str(&block).unwrap_or_else(|e| panic!("{e}\n{block}"));
            assert_eq!(parsed["mcp_servers"]["ax"]["command"].as_str(), Some(bin));
            assert_eq!(
                parsed["mcp_servers"]["ax"]["cwd"].as_str(),
                Some(PROCESS_CWD)
            );
        }
    }

    #[test]
    fn codex_config_gets_the_ax_section_and_loses_it_around_the_owners_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".codex").join("config.toml");
        assert_eq!(codex_config_without_ax(&path).unwrap(), None);
        assert_eq!(codex_config_with_ax(&path).unwrap(), FileAction::Created);
        assert_eq!(codex_config_with_ax(&path).unwrap(), FileAction::Unchanged);

        let theirs = "model = \"o3\"\n\n[mcp_servers.other]\ncommand = \"x\"\n";
        fs::write(&path, theirs).unwrap();
        assert_eq!(codex_config_with_ax(&path).unwrap(), FileAction::Updated);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(theirs), "{text}");
        assert!(text.contains("[mcp_servers.ax]\ncommand = "), "{text}");
        toml::from_str::<toml::Table>(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));

        assert_eq!(
            codex_config_without_ax(&path).unwrap(),
            Some(FileAction::Updated)
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
        assert_eq!(codex_config_without_ax(&path).unwrap(), None);
    }

    /// Two `ax init` at once: while one wrote Codex's config, the other read
    /// it empty or cut short and wrote ax's section alone. The owner's own
    /// settings in the file were gone.
    #[cfg(unix)]
    #[test]
    fn two_installs_at_once_keep_a_text_config_whole_and_its_other_lines() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let theirs = format!("model = \"{}\"\n", "x".repeat(64 * 1024));
        fs::write(&path, &theirs).unwrap();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let writers: Vec<_> = (0..2)
                .map(|_| {
                    scope.spawn(|| {
                        for _ in 0..200 {
                            codex_config_with_ax(&path).unwrap();
                            codex_config_without_ax(&path).unwrap();
                        }
                    })
                })
                .collect();
            let reader = scope.spawn(|| {
                let mut reads = 0u32;
                while !done.load(Ordering::Relaxed) {
                    let raw = fs::read_to_string(&path).unwrap();
                    assert!(
                        raw.starts_with(&theirs),
                        "read {reads} of {} bytes lost the owner's line",
                        raw.len()
                    );
                    reads += 1;
                }
            });
            let written: Vec<_> = writers.into_iter().map(|w| w.join()).collect();
            done.store(true, Ordering::Relaxed);
            reader.join().expect("a read saw a file that was not whole");
            for result in written {
                result.expect("an install failed");
            }
        });
        assert!(fs::read_to_string(&path).unwrap().starts_with(&theirs));
    }

    /// A read that fails is not an empty file. A Codex config with one byte
    /// that is not UTF-8 was replaced by ax's section alone, and Zed's tasks
    /// by the ax task alone.
    #[test]
    fn a_text_config_that_cannot_be_read_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        // "café" in Latin-1: the last byte is not UTF-8.
        let theirs: &[u8] = b"# caf\xe9\nmodel = \"o3\"\n";

        let codex = dir.path().join("config.toml");
        fs::write(&codex, theirs).unwrap();
        let err = codex_config_with_ax(&codex).unwrap_err();
        assert!(err.contains("left unchanged"), "{err}");
        assert_eq!(fs::read(&codex).unwrap(), theirs);
        assert_eq!(codex_config_without_ax(&codex).unwrap(), None);
        assert_eq!(fs::read(&codex).unwrap(), theirs);

        let tasks = dir.path().join("tasks.json");
        fs::write(&tasks, theirs).unwrap();
        let err = zed_tasks_file_with_ax(&tasks, "open http://127.0.0.1:7070").unwrap_err();
        assert!(err.contains("left unchanged"), "{err}");
        assert_eq!(fs::read(&tasks).unwrap(), theirs);
    }

    #[test]
    fn zed_tasks_get_the_ax_task_beside_the_owners_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("zed").join("tasks.json");
        let open = "open http://127.0.0.1:7070";
        assert_eq!(
            zed_tasks_file_with_ax(&path, open).unwrap(),
            FileAction::Created
        );
        assert_eq!(
            zed_tasks_file_with_ax(&path, open).unwrap(),
            FileAction::Unchanged
        );

        let theirs = "[\n  { \"label\": \"mine\", \"command\": \"make\" }\n]\n";
        fs::write(&path, theirs).unwrap();
        assert_eq!(
            zed_tasks_file_with_ax(&path, open).unwrap(),
            FileAction::Updated
        );
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"label\": \"mine\""), "{text}");
        assert!(command_center::zed_has_ax_task(&text), "{text}");
        assert_eq!(
            command_center::zed_tasks_without_ax(&text).as_deref(),
            Some(theirs)
        );
    }

    #[test]
    fn copilot_instructions_are_written_kept_and_never_over_a_hand_written_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instructions").join("ax.instructions.md");
        assert_eq!(
            install_copilot_instructions(&path).unwrap(),
            Some(FileAction::Created)
        );
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("ax_policy_capture") && text.contains("store_memory"));
        assert!(text.starts_with("---\napplyTo:"));
        assert_eq!(install_copilot_instructions(&path).unwrap(), None);
        fs::write(&path, "# my own\n").unwrap();
        assert!(install_copilot_instructions(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "# my own\n");
        assert!(!uninstall_copilot_instructions(&path));
        assert!(path.exists());
        fs::remove_file(&path).unwrap();
        install_copilot_instructions(&path).unwrap();
        assert!(uninstall_copilot_instructions(&path));
        assert!(!path.exists());
    }

    #[test]
    fn the_vscode_user_mcp_entry_is_added_with_a_backup_and_removed_again() {
        let home = tempfile::tempdir().unwrap();
        let path = vscode_user_mcp_paths(home.path()).remove(0);
        if !path.starts_with(home.path()) {
            // APPDATA or XDG_CONFIG_HOME points elsewhere: not written to.
            return;
        }
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"servers":{"other":{"type":"stdio","command":"x"}}}"#,
        )
        .unwrap();
        let report = install_vscode_user_mcp(home.path()).unwrap();
        assert!(report.touched());
        let config: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            config["servers"]["ax"]["args"],
            serde_json::json!(["serve", "--mcp"])
        );
        assert!(config["servers"]["ax"].get("cwd").is_none());
        assert_eq!(config["servers"]["other"]["command"], "x");
        let backups = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".ax-backup-"))
            .count();
        assert_eq!(backups, 1);
        assert!(!TARGETS.contains(&"vscode-user"));
        uninstall_vscode_user_mcp(home.path()).unwrap();
        let config: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(config["servers"].get("ax").is_none());
        assert_eq!(config["servers"]["other"]["command"], "x");
    }

    #[test]
    fn hermes_block_includes_path_arg() {
        let block = hermes_ax_block("ax");
        assert!(block.contains("- --path"));
        assert!(block.contains("cwd: ."));
    }

    #[test]
    fn vscode_uses_workspace_token_others_use_process_cwd() {
        assert_eq!(mcp_path_token("vscode"), VS_WORKSPACE);
        assert_eq!(mcp_path_token("windsurf"), PROCESS_CWD);
        assert_eq!(mcp_path_token("zed"), PROCESS_CWD);
        assert_eq!(mcp_path_token("continue"), PROCESS_CWD);
    }

    #[test]
    fn continue_entry_is_single_server_file() {
        let entry = continue_mcp_entry(true);
        assert_eq!(entry["name"], "ax");
        assert_eq!(entry["type"], "stdio");
        assert_eq!(entry["command"], "ax");
        assert!(entry.get("mcpServers").is_none());
        let args = entry["args"].as_array().expect("args");
        assert_eq!(args[3], PROCESS_CWD);
    }

    #[test]
    fn vscode_entry_uses_servers_shape_with_type_stdio() {
        let entry = vscode_mcp_entry();
        assert_eq!(entry["type"], "stdio");
        assert!(entry.get("mcpServers").is_none());
    }

    #[test]
    fn zed_entry_requires_source_custom() {
        let entry = zed_context_server_entry();
        assert_eq!(entry["source"], "custom");
        assert!(
            entry.get("cwd").is_none(),
            "Zed context_servers has no documented cwd field"
        );
    }

    fn temp_settings_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ax-installer-test-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        dir.join("settings.json")
    }

    #[test]
    fn c4_a_stale_claude_hook_path_is_replaced_in_place() {
        let path = temp_settings_path("stale-hook");
        let before = serde_json::json!({ "hooks": { "Stop": [
            { "hooks": [{ "type": "command", "command": "/tmp/ax-gone/bin/ax stop-hook" }] },
            { "hooks": [{ "type": "command", "command": "user-notify --done" }] }
        ]}});
        fs::write(&path, serde_json::to_string_pretty(&before).unwrap()).unwrap();

        let result = install_claude_hook(&path, "Stop", "stop-hook").unwrap();
        assert!(
            matches!(result, Some((_, FileAction::Updated))),
            "{result:?}"
        );
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let groups = value["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(
            groups[0]["hooks"][0]["command"],
            format!("{} stop-hook", crate::hooks::shell_bin(&ax_bin()))
        );
        assert_eq!(groups[1], before["hooks"]["Stop"][1]);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn c5_a_correct_claude_hook_is_left_byte_for_byte() {
        let path = temp_settings_path("correct-hook");
        install_claude_hook(&path, "Stop", "stop-hook").unwrap();
        let first = fs::read(&path).unwrap();
        let again = install_claude_hook(&path, "Stop", "stop-hook").unwrap();
        assert!(
            matches!(again, Some((_, FileAction::Unchanged))),
            "{again:?}"
        );
        assert_eq!(fs::read(&path).unwrap(), first);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn c5_a_correct_hook_in_a_hand_formatted_file_keeps_its_formatting() {
        let path = temp_settings_path("hand-formatted-hook");
        let command =
            serde_json::to_string(&format!("{} stop-hook", crate::hooks::shell_bin(&ax_bin())))
                .unwrap();
        let compact = format!(
            r#"{{"hooks":{{"Stop":[{{"hooks":[{{"type":"command","command":{command}}}]}}]}}}}"#
        );
        fs::write(&path, &compact).unwrap();
        let result = install_claude_hook(&path, "Stop", "stop-hook").unwrap();
        assert!(
            matches!(result, Some((_, FileAction::Unchanged))),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), compact);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn claude_stop_hook_install_is_idempotent_and_removable() {
        let path = temp_settings_path("stop-hook");

        let first = install_claude_hook(&path, "Stop", "stop-hook").unwrap();
        assert!(matches!(first, Some((_, FileAction::Created))));
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("stop-hook"));
        assert!(content.contains("\"Stop\""));

        // Second install call must be a no-op, not a duplicate entry.
        let second = install_claude_hook(&path, "Stop", "stop-hook").unwrap();
        assert!(matches!(second, Some((_, FileAction::Unchanged))));
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["hooks"]["Stop"].as_array().unwrap().len(), 1);

        let removed = remove_claude_hook(&path, "Stop", "stop-hook").unwrap();
        assert!(removed);
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["hooks"]["Stop"].as_array().unwrap().len(), 0);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn claude_hooks_for_different_events_do_not_collide() {
        let path = temp_settings_path("multi-hook");
        install_claude_hook(&path, "UserPromptSubmit", "prompt-hook").unwrap();
        install_claude_hook(&path, "Stop", "stop-hook").unwrap();
        install_claude_hook(&path, "SubagentStop", "stop-hook").unwrap();

        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["hooks"]["UserPromptSubmit"].as_array().unwrap().len(),
            1
        );
        assert_eq!(value["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(value["hooks"]["SubagentStop"].as_array().unwrap().len(), 1);

        // Removing the prompt hook must not disturb the Stop/SubagentStop hooks.
        remove_claude_hook(&path, "UserPromptSubmit", "prompt-hook").unwrap();
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["hooks"]["UserPromptSubmit"].as_array().unwrap().len(),
            0
        );
        assert_eq!(value["hooks"]["Stop"].as_array().unwrap().len(), 1);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_user_hook_that_only_mentions_the_subcommand_is_not_touched() {
        let path = temp_settings_path("user-hook-substring");
        let user_group = serde_json::json!({ "hooks": [
            { "type": "command", "command": "~/bin/notify-stop-hook.sh" },
            { "type": "command", "command": "say done" }
        ]});
        let before = serde_json::json!({ "hooks": { "Stop": [user_group.clone()] } });
        fs::write(&path, serde_json::to_string_pretty(&before).unwrap()).unwrap();

        install_claude_hook(&path, "Stop", "stop-hook").unwrap();
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let groups = value["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(groups[0], user_group, "user group was rewritten");
        assert_eq!(groups.len(), 2, "the ax hook gets its own group");

        remove_claude_hook(&path, "Stop", "stop-hook").unwrap();
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["hooks"]["Stop"], serde_json::json!([user_group]));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn uninstall_keeps_user_hooks_that_share_a_group_with_the_ax_hook() {
        let path = temp_settings_path("shared-group");
        let before = serde_json::json!({ "hooks": { "Stop": [{ "hooks": [
            { "type": "command", "command": "/usr/local/bin/ax stop-hook" },
            { "type": "command", "command": "say done" }
        ]}]}});
        fs::write(&path, serde_json::to_string_pretty(&before).unwrap()).unwrap();
        assert!(remove_claude_hook(&path, "Stop", "stop-hook").unwrap());
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            value["hooks"]["Stop"],
            serde_json::json!([{ "hooks": [{ "type": "command", "command": "say done" }] }])
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn ax_hook_commands_are_recognised_by_binary_and_exact_subcommand() {
        for ours in [
            "ax stop-hook",
            "/tmp/ax-gone/bin/ax stop-hook",
            "\"C:/Program Files/ax/ax.exe\" stop-hook",
            r"C:\ax\bin\AX.EXE stop-hook",
        ] {
            assert!(is_ax_hook_command(ours, "stop-hook"), "{ours}");
        }
        for theirs in [
            "~/bin/notify-stop-hook.sh",
            "ax stop-hook --extra",
            "max stop-hook",
            "ax prompt-hook",
            "echo ax stop-hook",
        ] {
            assert!(!is_ax_hook_command(theirs, "stop-hook"), "{theirs}");
        }
        assert!(is_ax_hook_command("ax turn-hook start", "turn-hook start"));
        assert!(!is_ax_hook_command("ax turn-hook stop", "turn-hook start"));
    }

    #[test]
    fn a_hook_written_by_a_binary_not_named_ax_is_still_recognised() {
        let bin = "/opt/build/ax_installer-1234";
        assert!(is_hook_command_of(
            "/opt/build/ax_installer-1234 stop-hook",
            "stop-hook",
            bin
        ));
        assert!(is_hook_command_of(
            "\"/opt/my build/ax-dev\" stop-hook",
            "stop-hook",
            "/opt/my build/ax-dev"
        ));
        assert!(!is_hook_command_of(
            "/opt/build/ax_installer-1234 stop-hook --extra",
            "stop-hook",
            bin
        ));
        assert!(!is_hook_command_of(
            "/opt/other/ax_installer-1234 stop-hook",
            "stop-hook",
            bin
        ));
        assert!(!is_hook_command_of(
            "~/bin/notify stop-hook",
            "stop-hook",
            ""
        ));
    }

    fn event_commands(value: &Value, event: &str) -> Vec<String> {
        value["hooks"][event]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["hooks"].as_array().unwrap().iter())
            .map(|h| h["command"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn claude_hooks_include_turn_start_once_and_uninstall_keeps_user_hooks() {
        let path = temp_settings_path("turn-hook");
        let user =
            serde_json::json!({ "hooks": [{ "type": "command", "command": "./my-prompt.sh" }] });
        let settings = serde_json::json!({ "hooks": { "UserPromptSubmit": [user] } });
        fs::write(&path, settings.to_string()).unwrap();

        for _ in 0..2 {
            for (event, hook_subcommand) in CLAUDE_HOOKS {
                install_claude_hook(&path, event, hook_subcommand).unwrap();
            }
        }
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let prompt = event_commands(&value, "UserPromptSubmit");
        assert_eq!(prompt.len(), 3, "{prompt:?}");
        assert_eq!(prompt[0], "./my-prompt.sh");
        let ending = |suffix: &str| prompt.iter().filter(|c| c.ends_with(suffix)).count();
        assert_eq!(ending(" prompt-hook"), 1, "{prompt:?}");
        assert_eq!(ending(" turn-hook start"), 1, "{prompt:?}");
        assert!(event_commands(&value, "Stop")[0].ends_with(" stop-hook"));

        for (event, hook_subcommand) in CLAUDE_HOOKS {
            remove_claude_hook(&path, event, hook_subcommand).unwrap();
        }
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let prompt = event_commands(&value, "UserPromptSubmit");
        assert_eq!(prompt, vec!["./my-prompt.sh".to_string()]);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}

#[cfg(test)]
mod unparsable_config_tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ax-installer-parse-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn assert_refused_and_untouched(path: &Path, original: &str) {
        let result = std::panic::catch_unwind(|| upsert_mcp_servers(path, "cursor"));
        match result {
            Ok(Err(msg)) => assert!(
                msg.contains(&path.display().to_string()),
                "message must name the file: {msg}"
            ),
            Ok(Ok(action)) => panic!("unparsable config was rewritten ({action:?})"),
            Err(_) => panic!("installer panicked on {original:?}"),
        }
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }

    #[test]
    fn invalid_json_is_left_untouched() {
        let dir = scratch("invalid");
        let path = dir.join("mcp.json");
        let original =
            "{\n  \"mcpServers\": { \"other\": { \"command\": \"x\" }, },\n  \"history\": [1],\n}\n";
        fs::write(&path, original).unwrap();
        assert_refused_and_untouched(&path, original);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn non_object_server_map_is_refused_without_panic() {
        let dir = scratch("array-map");
        let path = dir.join("mcp.json");
        for original in [
            "{\"mcpServers\": []}",
            "{\"mcpServers\": \"x\"}",
            "[1, 2]",
            "\"s\"",
        ] {
            fs::write(&path, original).unwrap();
            assert_refused_and_untouched(&path, original);
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn valid_json_keeps_every_other_key() {
        let dir = scratch("valid");
        let path = dir.join("mcp.json");
        fs::write(
            &path,
            "{\"mcpServers\":{\"other\":{\"command\":\"x\"}},\"projects\":{\"a\":1}}",
        )
        .unwrap();
        upsert_mcp_servers(&path, "cursor").unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["projects"]["a"], 1);
        assert!(v["mcpServers"]["ax"].is_object());
        let _ = fs::remove_dir_all(dir);
    }

    /// F-008: the Copilot CLI MCP config gets the ax server without
    /// `--path`; other servers and keys stay, and the old file is backed up.
    #[test]
    fn copilot_cli_mcp_config_is_merged_with_a_backup() {
        let home = scratch("copilot-home");
        let path = home.join(".copilot").join("mcp-config.json");

        // A new file: created, nothing to back up.
        let first = install_copilot_cli_mcp(&path).unwrap();
        assert_eq!(first.action, FileAction::Created);
        assert!(first.backup.is_none());
        let v: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["ax"]["type"], "local");
        assert_eq!(
            v["mcpServers"]["ax"]["args"],
            serde_json::json!(["serve", "--mcp"])
        );
        // Again: unchanged, no backup.
        let again = install_copilot_cli_mcp(&path).unwrap();
        assert_eq!(again.action, FileAction::Unchanged);
        assert!(again.backup.is_none());

        // The user's servers: kept, and their file backed up before the change.
        let original = "{\"mcpServers\":{\"figma\":{\"type\":\"http\",\"url\":\"https://x\"},\"ax\":{\"command\":\"old-ax\"}},\"other\":1}";
        fs::write(&path, original).unwrap();
        let changed = install_copilot_cli_mcp(&path).unwrap();
        assert_eq!(changed.action, FileAction::Updated);
        let backup = changed.backup.expect("a backup of the changed file");
        assert_eq!(fs::read_to_string(&backup).unwrap(), original);
        let v: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["figma"]["url"], "https://x");
        assert_eq!(v["other"], 1);
        assert_ne!(v["mcpServers"]["ax"]["command"], "old-ax");
        assert_eq!(v["mcpServers"]["ax"]["tools"], serde_json::json!(["*"]));

        // A file that is not JSON is left as it is.
        let broken = "{ not json";
        fs::write(&path, broken).unwrap();
        assert!(install_copilot_cli_mcp(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
        let _ = fs::remove_dir_all(home);
    }

    /// F-030: the Copilot CLI hook file has the read guard on `preToolUse`,
    /// also when a hook of the user's own already records turns.
    #[test]
    fn copilot_cli_hooks_have_the_read_guard() {
        let home = scratch("copilot-hooks");
        let path = home.join("hooks").join("ax.json");
        assert_eq!(
            install_copilot_cli_hooks(&path).unwrap(),
            Some(FileAction::Created)
        );
        let v: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let guard = v["hooks"]["preToolUse"][0]["bash"].as_str().unwrap();
        assert!(guard.ends_with("read-guard --ide copilot-cli"), "{guard}");
        assert!(v["hooks"]["preToolUse"][0]["powershell"]
            .as_str()
            .unwrap()
            .ends_with("read-guard --ide copilot-cli"));
        assert!(v["hooks"]["userPromptSubmitted"].is_array());
        // The payload of a compaction names no event: the command does.
        let compact = v["hooks"]["preCompact"][0]["bash"].as_str().unwrap();
        assert!(compact.ends_with("context-hook preCompact"), "{compact}");
        assert_eq!(install_copilot_cli_hooks(&path).unwrap(), None);

        // The user's own turn hook: only the guard is ours.
        fs::write(
            home.join("hooks").join("mine.json"),
            "{\"version\":1,\"hooks\":{\"userPromptSubmitted\":[{\"bash\":\"ax turn begin\"}]}}",
        )
        .unwrap();
        assert_eq!(
            install_copilot_cli_hooks(&path).unwrap(),
            Some(FileAction::Updated)
        );
        let v: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(v["hooks"]["userPromptSubmitted"].is_null());
        assert!(v["hooks"]["preCompact"].is_null());
        assert!(v["hooks"]["preToolUse"].is_array());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn a_commented_vscode_config_is_left_byte_for_byte() {
        let dir = scratch("vscode");
        let vscode = dir.join(".vscode");
        fs::create_dir_all(&vscode).unwrap();
        let path = vscode.join("mcp.json");
        let original =
            "{\n  // mine\n  \"servers\": {\n    \"other\": { \"command\": \"caf\u{e9}\" },\n  },\n}\n";
        fs::write(&path, original).unwrap();
        let err = install_vscode_lineage_mcp("vscode", &dir, "note").unwrap_err();
        assert!(err.contains("left unchanged"), "{err}");
        assert!(err.contains("mcp.json"), "{err}");
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert!(!vscode.join("mcp.json.ax-backup").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn jsonc_that_still_does_not_parse_is_left_untouched() {
        let dir = scratch("vscode-bad");
        let vscode = dir.join(".vscode");
        fs::create_dir_all(&vscode).unwrap();
        let path = vscode.join("mcp.json");
        let original = "{ \"servers\": { \"other\": } }";
        fs::write(&path, original).unwrap();
        assert!(install_vscode_lineage_mcp("vscode", &dir, "note").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_or_empty_file_starts_from_an_empty_object() {
        let dir = scratch("empty");
        let path = dir.join("mcp.json");
        upsert_mcp_servers(&path, "cursor").unwrap();
        fs::write(&path, "  \n").unwrap();
        upsert_mcp_servers(&path, "cursor").unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(v["mcpServers"]["ax"].is_object());
        let _ = fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod strip_jsonc_tests {
    use super::*;

    #[test]
    fn keeps_strings_and_removes_comments_and_trailing_commas() {
        let input = "{\n  // c\n  \"url\": \"http://x/*y*/\", /* b */\n  \"t\": \",}\", \"a\": [1, 2, ],\n  \"\u{e9}\": \"\u{1f600}\",\n}";
        let v: Value = serde_json::from_str(&strip_jsonc(input)).unwrap();
        assert_eq!(v["url"], "http://x/*y*/");
        assert_eq!(v["t"], ",}");
        assert_eq!(v["a"], serde_json::json!([1, 2]));
        assert_eq!(v["\u{e9}"], "\u{1f600}");
    }
}

#[cfg(test)]
mod hermes_yaml_tests {
    use super::*;

    const USER_CONFIG: &str = "\
model: anthropic/claude
# my servers
mcp_servers:
  github:
    command: npx
    args:
      - -y
      - github-mcp
    enabled: true
    timeout: 120
platform_toolsets:
  cli:
    - hermes-cli
    - mcp-github
  telegram:
    - hermes-telegram
display:
  enabled: true
";

    fn yaml(text: &str) -> serde_yaml::Value {
        serde_yaml::from_str(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    #[test]
    fn install_keeps_other_servers_and_toolsets() {
        let out = hermes_upsert(USER_CONFIG, "/opt/ax").unwrap();
        let v = yaml(&out);
        assert_eq!(v["mcp_servers"]["github"]["command"], "npx");
        assert_eq!(v["mcp_servers"]["github"]["enabled"], true);
        assert_eq!(v["mcp_servers"]["ax"]["command"], "/opt/ax");
        assert_eq!(v["mcp_servers"]["ax"]["enabled"], true);
        let cli: Vec<&str> = v["platform_toolsets"]["cli"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap())
            .collect();
        assert_eq!(cli, ["hermes-cli", "mcp-github", "mcp-ax"]);
        assert_eq!(v["platform_toolsets"]["telegram"][0], "hermes-telegram");
        assert_eq!(v["display"]["enabled"], true);
        assert_eq!(v["model"], "anthropic/claude");
        assert!(out.contains("# my servers\n"), "{out}");
        // A second install changes nothing.
        assert_eq!(hermes_upsert(&out, "/opt/ax").unwrap(), out);
    }

    #[test]
    fn uninstall_removes_only_the_ax_entries() {
        let installed = hermes_upsert(USER_CONFIG, "/opt/ax").unwrap();
        let out = hermes_remove(&installed).unwrap().expect("changed");
        assert_eq!(yaml(&out), yaml(USER_CONFIG));
        // Nothing to remove: no rewrite.
        assert_eq!(hermes_remove(USER_CONFIG).unwrap(), None);
    }

    #[test]
    fn install_into_an_empty_file_creates_both_blocks() {
        let out = hermes_upsert("", "ax").unwrap();
        let v = yaml(&out);
        assert_eq!(v["mcp_servers"]["ax"]["args"][0], "serve");
        assert_eq!(v["platform_toolsets"]["cli"][0], "mcp-ax");
        let removed = hermes_remove(&out).unwrap().expect("changed");
        assert!(yaml(&removed).get("mcp_servers").is_none(), "{removed}");
    }

    #[test]
    fn unparsable_yaml_is_refused() {
        let bad = "mcp_servers:\n  github: [unclosed\n";
        assert!(hermes_upsert(bad, "ax").is_err());
        assert!(hermes_remove(bad).is_err());
    }
}

#[cfg(test)]
mod jsonc_rewrite_tests {
    use super::*;

    #[test]
    fn a_commented_settings_file_is_never_rewritten() {
        let dir = std::env::temp_dir().join(format!(
            "ax-installer-jsonc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        // Zed settings and an OpenCode .jsonc file, each with comments and a
        // trailing comma: a rewrite would drop the comments.
        for name in ["settings.json", "opencode.jsonc"] {
            let path = dir.join(name);
            let original = "// my settings\n{\n  \"buffer_font_family\": \"Zed Mono \u{2014} Nerd\", // font\n  \"theme\": \"Caf\u{e9} \u{1f600}\",\n}\n";
            fs::write(&path, original).unwrap();
            let mut config = read_json_lenient(&path).unwrap();
            object_entry(&mut config, "context_servers", &path)
                .unwrap()
                .insert("ax".into(), zed_context_server_entry());
            let err = write_json_action(&path, &config).unwrap_err();
            assert!(err.contains("left unchanged"), "{name}: {err}");
            assert!(err.contains(name), "{name}: {err}");
            assert_eq!(fs::read_to_string(&path).unwrap(), original, "{name}");
            assert!(!dir.join(format!("{name}.ax-backup")).exists(), "{name}");
        }

        // A plain JSON file is still updated.
        let plain = dir.join("plain.json");
        fs::write(&plain, "{\"a\": 1}").unwrap();
        assert_eq!(
            write_json_action(&plain, &serde_json::json!({"a": 2})).unwrap(),
            FileAction::Updated
        );
        let v: Value = serde_json::from_str(&fs::read_to_string(&plain).unwrap()).unwrap();
        assert_eq!(v["a"], 2);
        let _ = fs::remove_dir_all(dir);
    }
}

//! Claude Code's `statusLine` setting runs `ax statusline` after each response.
//! Claude Code pipes a JSON object to it on stdin, with the plan's rate limits
//! (`rate_limits.<window>.used_percentage` and `resets_at`) when it has them;
//! `ax statusline` keeps those as snapshots in usage.db and prints a short line.
//!
//! Install never overwrites a status line silently: a command the user already
//! had is kept in `~/.ax/statusline.json` and `ax statusline` runs it first and
//! prints its output. `ax statusline uninstall` puts the user's command back and
//! records the opt-out, so a later install or upgrade leaves the setting alone.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::report::FileAction;

/// The environment variable that skips the status line on install, init and upgrade.
pub const OPT_OUT_ENV: &str = "AX_NO_STATUSLINE";

/// ax's own status line state, next to usage.db.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatuslineConfig {
    /// The user turned the status line off: install and upgrade do not set it.
    #[serde(default)]
    pub opt_out: bool,
    /// The `statusLine` object the user had before ax wrapped it. `ax statusline`
    /// runs its command first; uninstall writes it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chain: Option<Value>,
}

impl StatuslineConfig {
    /// The command of the wrapped status line, when there is one.
    pub fn chained_command(&self) -> Option<&str> {
        self.chain
            .as_ref()
            .and_then(|c| c.get("command"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|c| !c.is_empty())
    }
}

/// `~/.ax/statusline.json`.
pub fn config_path() -> Option<PathBuf> {
    ax_utils::paths::home_dir().map(|h| h.join(".ax").join("statusline.json"))
}

/// `~/.claude/settings.json` (or `$CLAUDE_CONFIG_DIR/settings.json`).
pub fn claude_settings_path() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("CLAUDE_CONFIG_DIR") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir).join("settings.json"));
        }
    }
    ax_utils::paths::home_dir().map(|h| h.join(".claude").join("settings.json"))
}

/// The saved state; a missing or unreadable file is the default (no opt-out, no chain).
pub fn load_config(path: &Path) -> StatuslineConfig {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_config(path: &Path, config: &StatuslineConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    ax_utils::atomic_write(path, body.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Whether `command` runs an ax binary (`ax`, `ax.exe`, or `this_bin`) with
/// exactly the argument `statusline`.
pub fn is_ax_statusline(command: &str, this_bin: &str) -> bool {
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
        || (!this_bin.is_empty() && program == this_bin);
    is_ax && rest.split_whitespace().eq(["statusline"])
}

/// What Claude Code's `statusLine` setting runs now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatuslineState {
    /// No status line, and no opt-out.
    NotSet,
    /// `ax statusline`, with the user's own command chained when there is one.
    Ax {
        command: String,
        chained: Option<String>,
    },
    /// Another command than ax.
    Other(String),
    /// The user turned it off (`ax statusline uninstall`, `--no-statusline` or `AX_NO_STATUSLINE`).
    OptedOut { current: Option<String> },
    /// The settings file could not be read.
    Unreadable(String),
}

fn status_command(settings: &Value) -> Option<String> {
    settings
        .get("statusLine")
        .and_then(|s| s.get("command"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn opted_out(config: &StatuslineConfig) -> bool {
    config.opt_out
        || std::env::var(OPT_OUT_ENV)
            .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
            .unwrap_or(false)
}

/// The status line state for `ax doctor`.
pub fn state(settings_path: &Path, config_path: &Path, this_bin: &str) -> StatuslineState {
    let config = load_config(config_path);
    let settings = match crate::targets::read_settings_json(settings_path) {
        Ok(v) => v,
        Err(e) => return StatuslineState::Unreadable(e),
    };
    let current = status_command(&settings);
    if opted_out(&config)
        && !current
            .as_deref()
            .is_some_and(|c| is_ax_statusline(c, this_bin))
    {
        return StatuslineState::OptedOut { current };
    }
    match current {
        None => StatuslineState::NotSet,
        Some(command) if is_ax_statusline(&command, this_bin) => StatuslineState::Ax {
            command,
            chained: config.chained_command().map(str::to_string),
        },
        Some(other) => StatuslineState::Other(other),
    }
}

/// What [`install`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatuslineInstall {
    pub action: FileAction,
    /// A line for the install report (a wrapped command, an opt-out, a problem).
    pub note: Option<String>,
}

/// Set Claude Code's `statusLine` to `<bin> statusline`. A command the user had
/// is kept in the config file and chained, never dropped; an older ax path is
/// updated in place. Nothing is written after an opt-out.
pub fn install(
    settings_path: &Path,
    config_path: &Path,
    bin: &str,
) -> Result<StatuslineInstall, String> {
    let mut config = load_config(config_path);
    if opted_out(&config) {
        return Ok(StatuslineInstall {
            action: FileAction::Skipped,
            note: Some(
                "Claude Code status line not set: turned off (ax statusline install turns it on)."
                    .into(),
            ),
        });
    }
    let ours = format!("{} statusline", crate::hooks::shell_bin(bin));
    let mut settings = crate::targets::read_settings_json(settings_path)?;
    let root = settings.as_object_mut().ok_or_else(|| {
        format!(
            "{} does not hold a JSON object; left unchanged",
            settings_path.display()
        )
    })?;
    let existing = root.get("statusLine").cloned().filter(|v| !v.is_null());
    let mut note = None;
    let next = match existing {
        None => serde_json::json!({ "type": "command", "command": ours, "padding": 0 }),
        Some(Value::Object(mut obj)) => {
            let command = obj
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if is_ax_statusline(&command, bin) {
                if command == ours {
                    return Ok(StatuslineInstall {
                        action: FileAction::Unchanged,
                        note: None,
                    });
                }
                obj.insert("command".into(), Value::String(ours));
                Value::Object(obj)
            } else if command.trim().is_empty() {
                return Ok(StatuslineInstall {
                    action: FileAction::Unchanged,
                    note: Some(format!(
                        "Claude Code status line left unchanged: {} has a statusLine without a command.",
                        settings_path.display()
                    )),
                });
            } else {
                config.chain = Some(Value::Object(obj.clone()));
                save_config(config_path, &config)?;
                note = Some(format!(
                    "Claude Code status line: ax now runs your command `{command}` first and keeps its output, \
                     then adds plan limits. Undo with `ax statusline uninstall`."
                ));
                obj.insert("type".into(), Value::String("command".into()));
                obj.insert("command".into(), Value::String(ours));
                Value::Object(obj)
            }
        }
        Some(_) => {
            return Ok(StatuslineInstall {
                action: FileAction::Unchanged,
                note: Some(format!(
                    "Claude Code status line left unchanged: statusLine in {} is not an object.",
                    settings_path.display()
                )),
            })
        }
    };
    root.insert("statusLine".into(), next);
    let action = crate::targets::write_settings_json(settings_path, &settings)?;
    Ok(StatuslineInstall { action, note })
}

/// Take ax out of the status line: the user's own command goes back, or the
/// setting is removed when ax set it on its own. With `opt_out`, install and
/// upgrade leave the status line alone from now on.
pub fn uninstall(
    settings_path: &Path,
    config_path: &Path,
    bin: &str,
    opt_out: bool,
) -> Result<FileAction, String> {
    let mut config = load_config(config_path);
    let mut action = FileAction::Unchanged;
    if settings_path.exists() {
        let mut settings = crate::targets::read_settings_json(settings_path)?;
        let is_ours = status_command(&settings).is_some_and(|c| is_ax_statusline(&c, bin));
        if is_ours {
            if let Some(root) = settings.as_object_mut() {
                match config.chain.take() {
                    Some(original) => {
                        root.insert("statusLine".into(), original);
                    }
                    None => {
                        root.remove("statusLine");
                    }
                }
            }
            action = crate::targets::write_settings_json(settings_path, &settings)?;
        }
    }
    config.chain = None;
    config.opt_out = opt_out;
    save_config(config_path, &config)?;
    Ok(action)
}

/// Clear the opt-out so the next install sets the status line again.
pub fn clear_opt_out(config_path: &Path) -> Result<(), String> {
    let mut config = load_config(config_path);
    if config.opt_out {
        config.opt_out = false;
        save_config(config_path, &config)?;
    }
    Ok(())
}

/// Record the opt-out (`--no-statusline`) without touching the settings file.
pub fn set_opt_out(config_path: &Path) -> Result<(), String> {
    let mut config = load_config(config_path);
    if !config.opt_out {
        config.opt_out = true;
        save_config(config_path, &config)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIN: &str = "/opt/ax/bin/ax";

    fn paths() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join(".claude").join("settings.json");
        let config = dir.path().join(".ax").join("statusline.json");
        (dir, settings, config)
    }

    fn read(path: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn a_missing_status_line_is_set_to_ax() {
        let (_d, settings, config) = paths();
        let done = install(&settings, &config, BIN).unwrap();
        assert_eq!(done.action, FileAction::Created);
        assert_eq!(
            read(&settings)["statusLine"]["command"],
            "/opt/ax/bin/ax statusline"
        );
        assert_eq!(read(&settings)["statusLine"]["type"], "command");
        assert!(matches!(
            state(&settings, &config, BIN),
            StatuslineState::Ax { chained: None, .. }
        ));
        // A second install changes nothing.
        assert_eq!(
            install(&settings, &config, BIN).unwrap().action,
            FileAction::Unchanged
        );
    }

    #[test]
    fn a_users_command_is_chained_not_overwritten_and_comes_back_on_uninstall() {
        let (_d, settings, config) = paths();
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let before = serde_json::json!({
            "model": "opus",
            "statusLine": { "type": "command", "command": "~/.claude/my-line.sh", "padding": 2 }
        });
        std::fs::write(&settings, before.to_string()).unwrap();
        let done = install(&settings, &config, BIN).unwrap();
        assert_eq!(done.action, FileAction::Updated);
        assert!(done.note.unwrap().contains("~/.claude/my-line.sh"));
        let after = read(&settings);
        assert_eq!(after["statusLine"]["command"], "/opt/ax/bin/ax statusline");
        assert_eq!(
            after["statusLine"]["padding"], 2,
            "the user's padding stays"
        );
        assert_eq!(after["model"], "opus", "other settings stay");
        assert_eq!(
            load_config(&config).chained_command(),
            Some("~/.claude/my-line.sh")
        );
        assert_eq!(
            state(&settings, &config, BIN),
            StatuslineState::Ax {
                command: "/opt/ax/bin/ax statusline".into(),
                chained: Some("~/.claude/my-line.sh".into())
            }
        );
        // Reinstalling does not chain ax to itself.
        install(&settings, &config, BIN).unwrap();
        assert_eq!(
            load_config(&config).chained_command(),
            Some("~/.claude/my-line.sh")
        );

        uninstall(&settings, &config, BIN, true).unwrap();
        assert_eq!(
            read(&settings),
            before,
            "the user's status line is back as it was"
        );
        assert!(load_config(&config).opt_out);
        // After the opt-out, install leaves the setting alone.
        let skipped = install(&settings, &config, BIN).unwrap();
        assert_eq!(skipped.action, FileAction::Skipped);
        assert_eq!(read(&settings), before);
        assert!(matches!(
            state(&settings, &config, BIN),
            StatuslineState::OptedOut { .. }
        ));
        clear_opt_out(&config).unwrap();
        assert_eq!(
            install(&settings, &config, BIN).unwrap().action,
            FileAction::Updated
        );
    }

    #[test]
    fn an_older_ax_path_is_updated_in_place() {
        let (_d, settings, config) = paths();
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(
            &settings,
            r#"{"statusLine":{"type":"command","command":"/old/place/ax statusline"}}"#,
        )
        .unwrap();
        install(&settings, &config, BIN).unwrap();
        assert_eq!(
            read(&settings)["statusLine"]["command"],
            "/opt/ax/bin/ax statusline"
        );
        assert_eq!(
            load_config(&config).chain,
            None,
            "an ax command is never chained"
        );
    }

    #[test]
    fn uninstall_without_a_chain_removes_the_setting() {
        let (_d, settings, config) = paths();
        install(&settings, &config, BIN).unwrap();
        uninstall(&settings, &config, BIN, false).unwrap();
        assert!(read(&settings).get("statusLine").is_none());
        assert!(!load_config(&config).opt_out);
    }

    #[test]
    fn an_invalid_settings_file_is_left_unchanged() {
        let (_d, settings, config) = paths();
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, "{ not json").unwrap();
        assert!(install(&settings, &config, BIN).is_err());
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), "{ not json");
    }

    #[test]
    fn ax_statusline_commands_are_recognised() {
        assert!(is_ax_statusline("ax statusline", BIN));
        assert!(is_ax_statusline(
            "\"C:\\Program Files\\ax\\ax.exe\" statusline",
            BIN
        ));
        assert!(is_ax_statusline("/opt/ax/bin/ax statusline", BIN));
        assert!(!is_ax_statusline("ax statusline --other", BIN));
        assert!(!is_ax_statusline("my-ax-wrapper statusline", BIN));
        assert!(!is_ax_statusline("~/.claude/statusline.sh", BIN));
    }
}

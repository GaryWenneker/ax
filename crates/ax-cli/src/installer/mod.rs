//! Installer for AI agent targets — CLI wrapper around ax-installer.

pub use ax_installer::{self};

use std::path::Path;

use ax_telemetry::telemetry;

use crate::ui::install_log;

pub struct InstallOptions {
    pub yes: bool,
    pub install_all: bool,
    /// When non-empty, only these target ids are wired (e.g. `vscode`).
    pub targets: Vec<String>,
    /// Rules/skills/instructions only — no MCP config, plugins, or IDE hooks.
    pub cli_only: bool,
    /// With `cli_only`: record `agents.mode = "cli-only"` in the project
    /// (an ax project only). `ax install --mode cli-only` sets it; `ax init`
    /// records the mode itself, only from an answer or `--mode`
    /// (P05-C01-A-F04).
    pub record_mode: bool,
}

pub fn run_installer(project_root: &Path, opts: InstallOptions) -> Result<(), String> {
    if !opts.yes && opts.targets.is_empty() {
        if let Ok(mut t) = telemetry().lock() {
            if !t.has_stored_choice() {
                if let Some(on) = crate::commands::telemetry::ask_installer_consent() {
                    t.set_enabled(on, "installer");
                    t.persist_sync();
                }
            }
        }
    }

    ax_installer::ensure_global_config();

    if let Ok(cursor) = ax_policy::seed_global_cursor_skills() {
        if !cursor.created.is_empty() {
            eprintln!(
                "Seeded {} baseline Cursor skill(s) in ~/.cursor/skills/",
                cursor.created.len()
            );
        }
    }

    if let Ok(global) = ax_policy::seed_global_policy() {
        if !global.created.is_empty() {
            eprintln!(
                "Seeded {} global policy file(s) in ~/.ax/global_policy/",
                global.created.len()
            );
        }
    }
    match crate::commands::init::store_seeded_skills_in_global_db_blocking() {
        Ok(names) if names.is_empty() => {}
        Ok(names) => eprintln!("Stored {} in ~/.ax/global.db", names.join(", ")),
        Err(e) => eprintln!("Note: seeded skills not stored in ~/.ax/global.db: {e}"),
    }
    match crate::commands::policy::dedup_global_blocking() {
        Ok(report) => {
            if let Some(note) = crate::commands::policy::dedup_note(&report) {
                eprintln!("{note}");
            }
        }
        Err(e) => eprintln!("Note: policy dedup skipped: {e}"),
    }

    install_log::intro(env!("CARGO_PKG_VERSION"));

    let summary = if opts.cli_only {
        ax_installer::cli_only::install_cli_only_with(
            project_root,
            &opts.targets,
            false,
            opts.record_mode,
        )?
    } else if !opts.targets.is_empty() {
        ax_installer::install_targets(project_root, &opts.targets)?
    } else {
        ax_installer::install_detected(project_root, opts.install_all || opts.yes)?
    };

    let warning = if summary.reports.is_empty() {
        Some(if opts.targets.is_empty() {
            "No supported agents detected. Install Cursor or Claude Code, or run with --all / --target."
        } else {
            "No files written for the requested --target value(s). Check the id (e.g. vscode, cursor)."
        })
    } else {
        None
    };

    let project_hint = if project_root == Path::new(".") {
        "<your-project>".to_string()
    } else {
        install_log::tildify(project_root)
    };

    install_log::render_install(&summary, &project_hint, warning);

    if let Ok(mut t) = telemetry().lock() {
        let ids: Vec<_> = summary.configured_targets();
        if !ids.is_empty() {
            t.record_lifecycle(
                "install",
                serde_json::json!({
                    "targets": ids,
                    "scope": "global",
                    "kind": "upgrade",
                }),
            );
            t.persist_sync();
        }
    }

    Ok(())
}

/// `ax uninstall`: ax's MCP entries from every agent config, then
/// (P05-R06-F05, plan decision 5) ax's agent instructions in the current
/// project, as `ax uninit` removes them: only ax content nobody edited goes,
/// everything kept is listed. `keep_instructions` leaves the instructions.
pub fn run_uninstall(keep_instructions: bool) -> Result<(), String> {
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let reports = ax_installer::uninstall_all(&root)?;
    install_log::render_uninstall(&reports, env!("CARGO_PKG_VERSION"));
    if keep_instructions {
        eprintln!("Kept ax's agent instructions (--keep-instructions).");
        return Ok(());
    }
    let removal = crate::commands::uninit::remove_instructions(&root)?;
    eprint!("{}", removal.describe());
    Ok(())
}

/// What the CLI-only half of an IDE reseed did, as project-relative paths;
/// `kept` entries read `path (reason)`, as `ax_policy::IdeSeedResult::kept`.
/// Removed content is listed in `updated` as `path (removed — why)`, as
/// the IDE seed lists it (the surfaces of integrations no longer selected,
/// and ax's entry in the project's MCP configs, P05-C01-A-F01/F05). `notes`
/// are lines for the user (an MCP config ax left alone).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CliReseed {
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub kept: Vec<String>,
    pub notes: Vec<String>,
}

/// The CLI-only half of the IDE reseed (P05-R06-F06). `ax_policy`'s IDE
/// seed only withdraws the MCP family from a cli-only project and cannot
/// call the installer, so `ax init`, `ax upgrade` and `ax policy sync --fix`
/// call this next to it: it writes or refreshes the CLI-only surfaces of
/// the recorded integrations (`ax_installer::cli_only::reseed_cli_only`).
/// Empty for a project in MCP mode. `force` also replaces edited ax blocks
/// and files.
pub fn reseed_cli_only(project_root: &Path, force: bool) -> Result<CliReseed, String> {
    let Some(summary) = ax_installer::cli_only::reseed_cli_only(project_root, force)? else {
        return Ok(CliReseed::default());
    };
    let rel = |path: &Path| -> String {
        path.strip_prefix(project_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    };
    let mut out = CliReseed::default();
    for report in &summary.reports {
        use ax_installer::cli_only::{DESELECTED_REPORT, MCP_ENTRIES_REPORT, NOTICE_REPORT};
        if report.id == DESELECTED_REPORT || report.id == MCP_ENTRIES_REPORT {
            for entry in &report.notes {
                if !out.updated.contains(entry) {
                    out.updated.push(entry.clone());
                }
            }
        } else if report.id == NOTICE_REPORT {
            out.notes.extend(report.notes.iter().cloned());
        }
        for file in &report.files {
            let list = match file.action {
                ax_installer::FileAction::Created => &mut out.created,
                ax_installer::FileAction::Updated => &mut out.updated,
                ax_installer::FileAction::Unchanged | ax_installer::FileAction::Skipped => continue,
            };
            let path = rel(&file.path);
            if !list.contains(&path) {
                list.push(path);
            }
        }
        for (path, reason) in &report.kept {
            let entry = format!("{} ({reason})", rel(path));
            if !out.kept.contains(&entry) {
                out.kept.push(entry);
            }
        }
    }
    Ok(out)
}

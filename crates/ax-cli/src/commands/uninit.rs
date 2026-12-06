use std::path::Path;

use ax_context::directory::get_ax_dir;
use ax_sync::git_hooks::{remove_git_sync_hooks, HookRemoval};

use crate::commands::resolve_target_dir;

/// Remove ax from a project: ax's agent instructions (unless
/// `keep_instructions`), the git sync hooks, then the `.ax/` directory.
/// Lists what `.ax/` holds and asks first; without a terminal the delete
/// needs `--yes`.
///
/// The instructions: on a terminal without `--yes` ax asks once; with
/// `--yes` or without a terminal it removes them. Either way only ax content
/// nobody edited goes (P05 decision 5); everything kept is listed.
pub async fn run(path: Option<String>, yes: bool, keep_instructions: bool) -> Result<(), String> {
    let root = resolve_target_dir(path);
    let ax_dir = get_ax_dir(&root);
    if ax_dir.exists() && !yes && !confirm(&describe(&ax_dir))? {
        return Err("cancelled; nothing was removed".into());
    }
    // Before `.ax/` goes: the install history there tells which shared
    // files ax created.
    if keep_instructions {
        eprintln!("Kept ax's agent instructions (--keep-instructions).");
    } else if remove_instructions_wanted(yes)? {
        let removal = remove_instructions(&root)?;
        eprint!("{}", removal.describe());
    } else {
        eprintln!("Kept ax's agent instructions.");
    }
    // Hooks first: if this fails, .ax/ is still there and `ax` keeps working.
    if let HookRemoval::KeptShared(other) =
        remove_git_sync_hooks(&root).map_err(|e| e.to_string())?
    {
        eprintln!(
            "Kept the ax lines in the shared git hooks: {} still uses ax.",
            other.display()
        );
    }
    if ax_dir.exists() {
        std::fs::remove_dir_all(&ax_dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// What deleting `ax_dir` removes, one entry per line.
fn describe(ax_dir: &Path) -> String {
    let mut names: Vec<String> = std::fs::read_dir(ax_dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let note = match name.as_str() {
                        "ax.db" => " (index and stored memories)",
                        "policy" => " (project rules and skills)",
                        "memory" => " (shared memories)",
                        "backups" => " (backups)",
                        _ => "",
                    };
                    let slash = if entry.path().is_dir() { "/" } else { "" };
                    format!("  {name}{slash}{note}")
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    format!(
        "ax uninit deletes {} and everything in it:\n{}",
        ax_dir.display(),
        names.join("\n")
    )
}

/// What [`remove_instructions`] did: the files whose ax content went and
/// the ones kept, each with the reason.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct InstructionRemoval {
    removed: Vec<String>,
    kept: Vec<String>,
}

impl InstructionRemoval {
    /// The report, one entry per line; empty when nothing was found.
    pub(crate) fn describe(&self) -> String {
        let mut out = String::new();
        if !self.removed.is_empty() {
            out.push_str("Removed ax's agent instructions from:\n");
            for rel in &self.removed {
                out.push_str(&format!("  {rel}\n"));
            }
        }
        if !self.kept.is_empty() {
            out.push_str(
                "Kept (edited, newer or not ax's to remove; delete by hand if unwanted):\n",
            );
            for entry in &self.kept {
                out.push_str(&format!("  {entry}\n"));
            }
        }
        out
    }
}

/// Remove ax's agent instructions from the project: the MCP-mode surfaces
/// (`ax_policy::remove_ide_surfaces`) and the CLI-only ones
/// (`ax_installer::cli_only::remove_cli_surfaces`), only while they are
/// unmodified ax content. `ax uninit` and `ax uninstall` (P05-R06-F05)
/// share it.
pub(crate) fn remove_instructions(root: &Path) -> Result<InstructionRemoval, String> {
    let ide = ax_policy::remove_ide_surfaces(root, false).map_err(|e| e.to_string())?;
    let cli = ax_installer::cli_only::remove_cli_surfaces(root, false)?;
    let mut out = InstructionRemoval {
        removed: ide.removed,
        kept: ide.kept,
    };
    for rel in cli.removed {
        if !out.removed.contains(&rel) {
            out.removed.push(rel);
        }
    }
    out.kept.extend(cli.kept);
    Ok(out)
}

/// Whether to remove ax's agent instructions: asked once on a terminal
/// without `--yes`; removed otherwise (only unmodified content goes).
fn remove_instructions_wanted(yes: bool) -> Result<bool, String> {
    use std::io::IsTerminal;
    if yes || !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Ok(true);
    }
    dialoguer::Confirm::new()
        .with_prompt(
            "Also remove ax's agent instructions (AGENTS.md block, IDE rules)? Edited files are kept",
        )
        .default(true)
        .interact()
        .map_err(|e| e.to_string())
}

fn confirm(summary: &str) -> Result<bool, String> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err(format!(
            "{summary}\nNo terminal to confirm; run `ax uninit --yes` to delete it."
        ));
    }
    eprintln!("{summary}");
    dialoguer::Confirm::new()
        .with_prompt("Delete it? This cannot be undone")
        .default(false)
        .interact()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_names_shared_policy_and_memory() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("policy")).unwrap();
        std::fs::create_dir_all(dir.path().join("memory")).unwrap();
        std::fs::write(dir.path().join("ax.db"), "").unwrap();
        let text = describe(dir.path());
        assert!(
            text.contains("policy/ (project rules and skills)"),
            "{text}"
        );
        assert!(text.contains("memory/ (shared memories)"), "{text}");
        assert!(text.contains("ax.db (index and stored memories)"), "{text}");
    }

    /// `ax uninit`: unmodified ax content goes from the MCP and CLI-only
    /// surfaces; edited files and the user's own text stay and are listed.
    #[test]
    fn removing_instructions_keeps_edited_files_and_user_text() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let surfaces = ax_policy::manual_bootstrap(Some(root), "cursor").unwrap();
        for surface in &surfaces {
            let path = root.join(&surface.path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let text = if surface.kind == "block" {
                format!("# Our notes\n\n{}\n", surface.text)
            } else {
                surface.text.clone()
            };
            std::fs::write(&path, text).unwrap();
        }
        let rule = root.join(".cursor/rules/ax.mdc");
        let edited = format!(
            "{}\nOur own line.\n",
            std::fs::read_to_string(&rule).unwrap()
        );
        std::fs::write(&rule, &edited).unwrap();

        let removal = remove_instructions(root).unwrap();
        let agents = std::fs::read_to_string(root.join("AGENTS.md")).unwrap();
        assert!(agents.contains("# Our notes"), "{agents}");
        assert!(!agents.contains("AX_START"), "{agents}");
        assert!(
            removal.removed.iter().any(|r| r == "AGENTS.md"),
            "{removal:?}"
        );
        assert_eq!(std::fs::read_to_string(&rule).unwrap(), edited);
        assert!(
            removal
                .kept
                .iter()
                .any(|k| k.starts_with(".cursor/rules/ax.mdc (")),
            "{removal:?}"
        );
        let text = removal.describe();
        assert!(
            text.contains("Removed ax's agent instructions from:"),
            "{text}"
        );
        assert!(text.contains("  .cursor/rules/ax.mdc ("), "{text}");
    }

    #[test]
    fn removing_instructions_from_a_project_without_them_reports_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("AGENTS.md"), "# Ours\n").unwrap();
        let removal = remove_instructions(dir.path()).unwrap();
        assert_eq!(removal, InstructionRemoval::default());
        assert_eq!(removal.describe(), "");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("AGENTS.md")).unwrap(),
            "# Ours\n"
        );
    }
}

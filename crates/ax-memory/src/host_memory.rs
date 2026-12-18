//! Import from a host's own memory store into ax (F-021).
//!
//! GitHub Copilot in VS Code has a memory tool (`store_memory`, `/memories`)
//! that keeps Markdown files under
//! `<VS Code user folder>/globalStorage/github.copilot-chat/memory-tool/memories`.
//! What an agent stored there is invisible to ax. This module reads those
//! files, never changes them, and turns each into a pending memory proposal
//! (`ax intel proposals`): the user accepts or dismisses each one, as with any
//! other proposal. A file that was imported before is a duplicate and adds
//! nothing.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::intel::{self, Proposal, Proposed};

/// The host id of the VS Code Copilot memory tool.
pub const VSCODE_COPILOT: &str = "vscode-copilot";
/// The `origin` of a proposal imported from the VS Code memory tool.
pub const VSCODE_ORIGIN: &str = "import:vscode-memory";

/// Biggest memory file read; a larger one is reported and left out.
const MAX_FILE_BYTES: u64 = 64 * 1024;
/// Most files read in one import.
const MAX_FILES: usize = 500;

/// The VS Code user folders (stable and Insiders) of this system, under `home`.
fn vscode_user_dirs(home: &Path) -> Vec<PathBuf> {
    let mut bases = Vec::new();
    if cfg!(target_os = "macos") {
        bases.push(home.join("Library").join("Application Support"));
    } else if cfg!(windows) {
        match std::env::var_os("APPDATA") {
            Some(appdata) => bases.push(PathBuf::from(appdata)),
            None => bases.push(home.join("AppData").join("Roaming")),
        }
    } else {
        match std::env::var_os("XDG_CONFIG_HOME") {
            Some(config) => bases.push(PathBuf::from(config)),
            None => bases.push(home.join(".config")),
        }
    }
    let mut dirs = Vec::new();
    for base in bases {
        for app in ["Code", "Code - Insiders", "VSCodium"] {
            dirs.push(base.join(app).join("User"));
        }
    }
    dirs
}

/// The memory-tool folders that exist on this computer.
pub fn vscode_memory_dirs(home: &Path) -> Vec<PathBuf> {
    vscode_user_dirs(home)
        .into_iter()
        .map(|user| {
            user.join("globalStorage")
                .join("github.copilot-chat")
                .join("memory-tool")
                .join("memories")
        })
        .filter(|dir| dir.is_dir())
        .collect()
}

/// The memory files under `dir`, in a stable order; `.md` and `.txt` only.
fn memory_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // A link is not followed: the import reads this folder only.
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("txt"))
            {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// One memory file as it would be proposed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostMemory {
    /// The file, as a path under the memory folder.
    pub file: String,
    pub title: String,
    /// `added`, `duplicate` (already proposed or accepted), `would add`
    /// (dry run), or `skipped` (too large, empty, unreadable).
    pub state: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub proposal: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// What an import from a host memory store did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostMemoryImport {
    pub host: String,
    pub dirs: Vec<String>,
    pub dry_run: bool,
    pub memories: Vec<HostMemory>,
    pub added: usize,
    pub duplicates: usize,
    pub skipped: usize,
}

/// The title of a memory file: its first heading or first line, else the file name.
fn title_of(rel: &str, text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let line = line.trim_start_matches('#').trim();
    let line = line.trim_start_matches(['-', '*']).trim();
    if line.is_empty() {
        rel.to_string()
    } else {
        line.chars().take(120).collect()
    }
}

/// Imports the VS Code Copilot memory files into `root`'s proposals. `dirs`
/// overrides the folders found under `home` (tests, or `--dir`). The source
/// files are only read.
pub fn import_vscode_memories(
    root: &Path,
    home: &Path,
    dirs: Option<Vec<PathBuf>>,
    dry_run: bool,
) -> Result<HostMemoryImport, String> {
    let dirs = dirs.unwrap_or_else(|| vscode_memory_dirs(home));
    let mut report = HostMemoryImport {
        host: VSCODE_COPILOT.into(),
        dirs: dirs.iter().map(|d| d.display().to_string()).collect(),
        dry_run,
        ..Default::default()
    };
    let mut seen = 0usize;
    for dir in &dirs {
        if !dir.is_dir() {
            return Err(format!("{} is not a folder", dir.display()));
        }
        for path in memory_files(dir) {
            seen += 1;
            if seen > MAX_FILES {
                break;
            }
            let rel = path
                .strip_prefix(dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let mut row = HostMemory {
                file: rel.clone(),
                title: rel.clone(),
                state: String::new(),
                proposal: String::new(),
                reason: String::new(),
            };
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let text = if size > MAX_FILE_BYTES {
                Err(format!("larger than {} KB", MAX_FILE_BYTES / 1024))
            } else {
                std::fs::read_to_string(&path).map_err(|e| e.to_string())
            };
            let text = match text {
                Ok(text) if text.trim().is_empty() => Err("empty".to_string()),
                other => other,
            };
            let text = match text {
                Ok(text) => text,
                Err(reason) => {
                    row.state = "skipped".into();
                    row.reason = reason;
                    report.skipped += 1;
                    report.memories.push(row);
                    continue;
                }
            };
            row.title = title_of(&rel, &text);
            let body = format!(
                "{}\n\n(Imported from the VS Code Copilot memory tool: {rel}.)",
                text.trim()
            );
            let proposal = Proposal {
                id: String::new(),
                kind: "preference".into(),
                title: row.title.clone(),
                body,
                trigger: String::new(),
                topic: String::new(),
                turn_id: String::new(),
                session_id: String::new(),
                at_ms: 0,
                status: "pending".into(),
                memory_id: String::new(),
                origin: VSCODE_ORIGIN.into(),
                source: String::new(),
            };
            if dry_run {
                let duplicate = intel::proposals(root)
                    .iter()
                    .any(|p| p.status != "dismissed" && p.title == proposal.title);
                if duplicate {
                    row.state = "duplicate".into();
                    report.duplicates += 1;
                } else {
                    row.state = "would add".into();
                    report.added += 1;
                }
            } else {
                match intel::propose(root, proposal)? {
                    Proposed::Added(p) => {
                        row.state = "added".into();
                        row.proposal = p.id;
                        report.added += 1;
                    }
                    Proposed::Duplicate(p) => {
                        row.state = "duplicate".into();
                        row.proposal = p.id;
                        report.duplicates += 1;
                    }
                }
            }
            report.memories.push(row);
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<(String, Vec<u8>)> = memory_files(dir)
            .into_iter()
            .map(|p| (p.display().to_string(), std::fs::read(&p).unwrap()))
            .collect();
        out.sort();
        out
    }

    #[test]
    fn vscode_memories_become_proposals_and_the_source_is_left_as_it_was() {
        let project = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(project.path().join(".ax")).unwrap();
        let source = tempfile::tempdir().unwrap();
        let mem = source.path().join("memories");
        std::fs::create_dir_all(mem.join("repo")).unwrap();
        std::fs::write(
            mem.join("prefs.md"),
            "# Build with CARGO_INCREMENTAL=0\n\nThe user wants clean builds.\n",
        )
        .unwrap();
        std::fs::write(
            mem.join("repo").join("notes.md"),
            "- Tests use a temp HOME\n",
        )
        .unwrap();
        std::fs::write(mem.join("empty.md"), "  \n").unwrap();
        std::fs::write(mem.join("image.png"), [0u8, 1, 2]).unwrap();
        let before = tree(&mem);

        let dry =
            import_vscode_memories(project.path(), source.path(), Some(vec![mem.clone()]), true)
                .unwrap();
        assert_eq!((dry.added, dry.duplicates, dry.skipped), (2, 0, 1));
        assert!(intel::proposals(project.path()).is_empty());

        let first = import_vscode_memories(
            project.path(),
            source.path(),
            Some(vec![mem.clone()]),
            false,
        )
        .unwrap();
        assert_eq!((first.added, first.duplicates, first.skipped), (2, 0, 1));
        let proposals = intel::proposals(project.path());
        assert_eq!(proposals.len(), 2);
        assert!(proposals
            .iter()
            .all(|p| p.origin == VSCODE_ORIGIN && p.status == "pending" && p.kind == "preference"));
        assert!(proposals
            .iter()
            .any(|p| p.title == "Build with CARGO_INCREMENTAL=0"));
        assert!(proposals
            .iter()
            .any(|p| p.title == "Tests use a temp HOME"
                && p.body.contains("memory tool: repo/notes.md")));

        // Again: nothing new.
        let again = import_vscode_memories(
            project.path(),
            source.path(),
            Some(vec![mem.clone()]),
            false,
        )
        .unwrap();
        assert_eq!((again.added, again.duplicates), (0, 2));
        assert_eq!(intel::proposals(project.path()).len(), 2);

        // Read only: every file is as it was.
        assert_eq!(tree(&mem), before);
    }

    #[test]
    fn the_memory_folder_is_found_under_the_vscode_user_folder() {
        let home = tempfile::tempdir().unwrap();
        assert!(vscode_memory_dirs(home.path()).is_empty());
        let user = vscode_user_dirs(home.path()).remove(0);
        if !user.starts_with(home.path()) {
            // APPDATA or XDG_CONFIG_HOME points elsewhere: not written to.
            return;
        }
        let mem = user
            .join("globalStorage")
            .join("github.copilot-chat")
            .join("memory-tool")
            .join("memories");
        std::fs::create_dir_all(&mem).unwrap();
        assert_eq!(vscode_memory_dirs(home.path()), vec![mem]);
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let project = tempfile::tempdir().unwrap();
        let missing = project.path().join("nope");
        assert!(
            import_vscode_memories(project.path(), project.path(), Some(vec![missing]), true)
                .is_err()
        );
    }
}

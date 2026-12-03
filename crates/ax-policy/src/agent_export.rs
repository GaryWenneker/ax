//! The copy of an agent that Claude Code reads: `.claude/agents/<name>.md`.
//!
//! Ax owns such a file only when it wrote the file and the content still has
//! the hash Ax recorded. A file Ax does not own is never written or removed.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// The IDE folder, relative to the project root, with `/` separators.
pub const IDE_AGENTS_DIR: &str = ".claude/agents";

pub const NO_IDE_FOLDER_REASON: &str = "no Claude Code folder in this project";

/// What the IDE copy of one agent is, as `ax_agents` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentExport {
    /// `written` (Ax owns the file), `none` (no file) or `conflict` (a file
    /// Ax does not own is in the way).
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl AgentExport {
    fn none(reason: Option<&str>) -> Self {
        Self {
            state: "none",
            path: None,
            reason: reason.map(str::to_string),
        }
    }

    fn written(name: &str) -> Self {
        Self {
            state: "written",
            path: Some(ide_rel_path(name)),
            reason: None,
        }
    }

    /// The IDE file could not be written or removed. The agent itself is
    /// saved; the answer says what is in the way.
    pub(crate) fn failed(name: &str, error: &str) -> Self {
        Self::conflict(
            name,
            format!("{} could not be changed: {error}", ide_rel_path(name)),
        )
    }

    fn conflict(name: &str, reason: String) -> Self {
        Self {
            state: "conflict",
            path: Some(ide_rel_path(name)),
            reason: Some(reason),
        }
    }
}

/// A file in the IDE folder that no agent in policy is named after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnmanagedAgent {
    pub name: String,
    pub path: String,
}

pub fn ide_rel_path(name: &str) -> String {
    format!("{IDE_AGENTS_DIR}/{name}.md")
}

fn claude_dir(project_root: &Path) -> PathBuf {
    project_root.join(".claude")
}

fn ide_dir(project_root: &Path) -> PathBuf {
    claude_dir(project_root).join("agents")
}

fn ide_file(project_root: &Path, name: &str) -> PathBuf {
    ide_dir(project_root).join(format!("{name}.md"))
}

pub(crate) fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

pub(crate) fn bytes_hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

#[derive(Debug, PartialEq, Eq)]
enum IdeFile {
    /// The project has no `.claude` folder.
    NoFolder,
    /// `.claude`, `.claude/agents` or the file is a symbolic link.
    Link,
    Absent,
    /// The file has the hash Ax recorded for it.
    Owned,
    /// A file (or folder) Ax did not write, or one changed since.
    Foreign,
}

fn inspect(project_root: &Path, name: &str, recorded_hash: Option<&str>) -> IdeFile {
    let claude = claude_dir(project_root);
    if is_symlink(&claude) {
        return IdeFile::Link;
    }
    if !claude.is_dir() {
        return IdeFile::NoFolder;
    }
    let file = ide_file(project_root, name);
    if is_symlink(&ide_dir(project_root)) || is_symlink(&file) {
        return IdeFile::Link;
    }
    let Ok(meta) = std::fs::symlink_metadata(&file) else {
        return IdeFile::Absent;
    };
    if !meta.is_file() {
        return IdeFile::Foreign;
    }
    match (std::fs::read(&file), recorded_hash) {
        (Ok(bytes), Some(hash)) if bytes_hash(&bytes) == hash => IdeFile::Owned,
        _ => IdeFile::Foreign,
    }
}

/// Whether `.claude`, `.claude/agents` or the file itself is a link.
pub fn reached_through_link(project_root: &Path, name: &str) -> bool {
    inspect(project_root, name, None) == IdeFile::Link
}

fn link_reason(name: &str) -> String {
    format!(
        "{} is reached through a symbolic link; Ax does not follow it",
        ide_rel_path(name)
    )
}

fn foreign_reason(name: &str) -> String {
    format!(
        "{} was not written by Ax, or was changed since; Ax leaves it alone",
        ide_rel_path(name)
    )
}

/// The state of the IDE copy, without changing anything.
pub fn export_state(project_root: &Path, name: &str, recorded_hash: Option<&str>) -> AgentExport {
    match inspect(project_root, name, recorded_hash) {
        IdeFile::NoFolder => AgentExport::none(Some(NO_IDE_FOLDER_REASON)),
        IdeFile::Link => AgentExport::conflict(name, link_reason(name)),
        IdeFile::Absent => AgentExport::none(None),
        IdeFile::Owned => AgentExport::written(name),
        IdeFile::Foreign => AgentExport::conflict(name, foreign_reason(name)),
    }
}

/// What a sync did, and the hash to record for the file (`None` clears it).
pub(crate) struct SyncOutcome {
    pub export: AgentExport,
    /// `Some(new)` when the recorded hash must change; `new` is the hash to
    /// store, or `None` to forget the file.
    pub record: Option<Option<String>>,
}

/// Bring the IDE copy in step with the agent: write it for an enabled agent,
/// remove it for a disabled or deleted one (`content` is `None`). Only an
/// absent or owned file is touched.
pub(crate) fn sync_export(
    project_root: &Path,
    name: &str,
    content: Option<&str>,
    recorded_hash: Option<&str>,
) -> Result<SyncOutcome, String> {
    let outcome = match (inspect(project_root, name, recorded_hash), content) {
        (IdeFile::NoFolder, _) => SyncOutcome {
            export: AgentExport::none(Some(NO_IDE_FOLDER_REASON)),
            record: Some(None),
        },
        (IdeFile::Link, _) => SyncOutcome {
            export: AgentExport::conflict(name, link_reason(name)),
            record: None,
        },
        (IdeFile::Foreign, Some(_)) => SyncOutcome {
            export: AgentExport::conflict(name, foreign_reason(name)),
            record: None,
        },
        // A deleted or disabled agent leaves a file it does not own behind.
        (IdeFile::Foreign, None) => SyncOutcome {
            export: AgentExport::conflict(name, foreign_reason(name)),
            record: Some(None),
        },
        (IdeFile::Absent | IdeFile::Owned, Some(content)) => {
            let dir = ide_dir(project_root);
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let file = ide_file(project_root, name);
            // Whole or not at all: a write cut off half way (a full disk)
            // must not leave a truncated copy that Ax no longer owns.
            ax_utils::fs_safe::atomic_write(&file, content.as_bytes())
                .map_err(|e| format!("{}: {e}", file.display()))?;
            SyncOutcome {
                export: AgentExport::written(name),
                record: Some(Some(bytes_hash(content.as_bytes()))),
            }
        }
        (IdeFile::Owned, None) => {
            let file = ide_file(project_root, name);
            std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            SyncOutcome {
                export: AgentExport::none(None),
                record: Some(None),
            }
        }
        (IdeFile::Absent, None) => SyncOutcome {
            export: AgentExport::none(None),
            record: Some(None),
        },
    };
    Ok(outcome)
}

/// Read an IDE file for import. Refuses a link and a missing file; the name is
/// validated by the caller, so the path cannot leave the folder.
pub(crate) fn read_for_import(project_root: &Path, name: &str) -> Result<Vec<u8>, String> {
    match inspect(project_root, name, None) {
        IdeFile::NoFolder => Err(NO_IDE_FOLDER_REASON.to_string()),
        IdeFile::Link => Err(link_reason(name)),
        IdeFile::Absent => Err(format!("no file {}", ide_rel_path(name))),
        IdeFile::Owned | IdeFile::Foreign => {
            let file = ide_file(project_root, name);
            if !file.is_file() {
                return Err(format!("{} is not a file", ide_rel_path(name)));
            }
            std::fs::read(&file).map_err(|e| format!("{}: {e}", ide_rel_path(name)))
        }
    }
}

/// Files in the IDE folder that no agent in policy is named after, by name.
/// Links are left out: Ax never reads through one.
pub fn unmanaged_agents(project_root: &Path, managed: &[String]) -> Vec<UnmanagedAgent> {
    if is_symlink(&claude_dir(project_root)) || is_symlink(&ide_dir(project_root)) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(ide_dir(project_root)) else {
        return Vec::new();
    };
    let mut found: Vec<UnmanagedAgent> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || path.extension().and_then(|e| e.to_str()) != Some("md") {
                return None;
            }
            let name = path.file_stem()?.to_str()?.to_string();
            // A file whose name cannot name an agent could never be imported.
            if !crate::agents::is_valid_agent_name(&name) {
                return None;
            }
            if managed.iter().any(|m| m == &name) {
                return None;
            }
            Some(UnmanagedAgent {
                path: ide_rel_path(&name),
                name,
            })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

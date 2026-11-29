//! The vault folders of a project: extra directories of the machine, each
//! optionally imported into memory. The Command Center and the remote MCP
//! server both read and write this list (`.ax/vault-folders.json`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const CONFIG_FILE: &str = "vault-folders.json";
pub const MAX_FOLDERS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultFolder {
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub index: bool,
}

fn config_path(project_root: &Path) -> PathBuf {
    project_root.join(".ax").join(CONFIG_FILE)
}

/// The configured folders. A missing or unreadable file is an empty list.
pub fn load(project_root: &Path) -> Vec<VaultFolder> {
    std::fs::read(config_path(project_root))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn find(project_root: &Path, name: &str) -> Option<VaultFolder> {
    load(project_root).into_iter().find(|f| f.name == name)
}

/// Check names and paths; paths come back canonical.
pub fn validate(list: Vec<VaultFolder>) -> Result<Vec<VaultFolder>, String> {
    if list.len() > MAX_FOLDERS {
        return Err(format!("at most {MAX_FOLDERS} vault folders"));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for mut folder in list {
        folder.name = folder.name.trim().to_string();
        if !valid_name(&folder.name) {
            return Err(format!(
                "\"{}\": a name is 1-32 letters, digits, spaces, '-' or '_'",
                folder.name
            ));
        }
        if !seen.insert(folder.name.to_lowercase()) {
            return Err(format!("\"{}\" is used twice", folder.name));
        }
        if !folder.path.is_absolute() {
            return Err(format!(
                "{}: the path must be absolute",
                folder.path.display()
            ));
        }
        let canonical = folder
            .path
            .canonicalize()
            .map_err(|_| format!("{}: the folder does not exist", folder.path.display()))?;
        if !canonical.is_dir() {
            return Err(format!("{}: not a folder", folder.path.display()));
        }
        folder.path = canonical;
        out.push(folder);
    }
    Ok(out)
}

/// A folder name: 1 to 32 letters, digits, spaces, `-` or `_`.
pub fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-'))
}

/// Replaces the list, atomically.
pub fn save(project_root: &Path, list: &[VaultFolder]) -> std::io::Result<()> {
    let path = config_path(project_root);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(list).map_err(std::io::Error::other)?;
    ax_utils::atomic_write(&path, text.as_bytes())
}

//! The default project of chats that name none (F-039, T-014).
//!
//! A vendor chat that ran outside any ax project (a VS Code empty window, a
//! Copilot Agents chat in `~/.copilot/chats/<id>`, a terminal in the home
//! folder) has no project to write its turns into. Without a default it waits
//! under Unassigned until someone assigns it. With one, set by the person in
//! `~/.ax/config.json`:
//!
//! ```json
//! { "history": { "defaultProject": "/Users/me/notes" } }
//! ```
//!
//! such a chat is written into that project at once, with the folder it ran in
//! kept as its source folder, so it reaches History. The default is never
//! guessed: it is off until set (`ax history default-project <folder>`,
//! `ax_history action=default_project path=<folder>`). Chats parked before it
//! was set stay assignable (`ax history assign`); a chat someone assigned keeps
//! that project.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The section and key in `~/.ax/config.json`.
pub const SECTION: &str = "history";
pub const KEY: &str = "defaultProject";

/// The default project in `config` (a `config.json`), when it is set and still an ax project.
pub fn read_from(config: &Path) -> Option<PathBuf> {
    let text = std::fs::read(config).ok()?;
    let root = crate::budget::parse_config_json(&text).ok()?;
    let path = root.get(SECTION)?.get(KEY)?.as_str()?.trim();
    if path.is_empty() {
        return None;
    }
    let path = PathBuf::from(path);
    usable(&path).then_some(path)
}

/// The default project set on this machine (`~/.ax/config.json`), if any.
pub fn configured() -> Option<PathBuf> {
    read_from(&crate::budget::global_config_path()?)
}

/// What is set in `config`, also when it is no ax project any more (for display).
pub fn raw_from(config: &Path) -> Option<String> {
    let text = std::fs::read(config).ok()?;
    let root = crate::budget::parse_config_json(&text).ok()?;
    root.get(SECTION)?
        .get(KEY)?
        .as_str()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
}

fn usable(path: &Path) -> bool {
    let home = ax_utils::paths::home_dir();
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    // The home folder holds `~/.ax` but is never a project.
    path.is_absolute()
        && crate::project_store::history_db_path(path).is_some()
        && home.is_none_or(|h| canon(&h) != canon(path))
}

/// Set (`Some`) or clear (`None`) the default project in `config`. A folder that
/// is no ax project is refused. Returns what is set now.
pub fn set_in(config: &Path, project: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let chosen = match project {
        Some(path) => {
            let path = path
                .canonicalize()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if !usable(&path) {
                return Err(format!(
                    "{} is not an ax project (no .ax folder, or the home folder); run ax init there first",
                    path.display()
                ));
            }
            Some(path)
        }
        None => None,
    };
    crate::budget::edit_json_file(config, |obj| {
        match &chosen {
            Some(path) => {
                let section = obj
                    .entry(SECTION)
                    .or_insert_with(|| Value::Object(Default::default()));
                let Some(section) = section.as_object_mut() else {
                    return Err(format!("{SECTION} is not an object"));
                };
                section.insert(KEY.into(), Value::String(path.display().to_string()));
            }
            None => {
                if let Some(section) = obj.get_mut(SECTION).and_then(Value::as_object_mut) {
                    section.remove(KEY);
                    if section.is_empty() {
                        obj.remove(SECTION);
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(chosen)
}

/// [`set_in`] on this machine's `~/.ax/config.json`.
pub fn set(project: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let config =
        crate::budget::global_config_path().ok_or("no home folder for ~/.ax/config.json")?;
    set_in(&config, project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_project_is_set_read_and_cleared() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config.json");
        std::fs::write(&config, "{\"budget\": {\"monthly\": 10}}\n").unwrap();
        let project = tmp.path().join("notes");
        std::fs::create_dir_all(project.join(".ax")).unwrap();
        assert_eq!(read_from(&config), None, "off until set");
        let set = set_in(&config, Some(&project)).unwrap().unwrap();
        assert_eq!(read_from(&config), Some(set.clone()));
        // Other settings stay.
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.contains("\"monthly\": 10"), "{text}");
        // A folder that is no ax project is refused and nothing changes.
        let plain = tmp.path().join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert!(set_in(&config, Some(&plain)).is_err());
        assert_eq!(read_from(&config), Some(set));
        set_in(&config, None).unwrap();
        assert_eq!(read_from(&config), None);
        assert!(!std::fs::read_to_string(&config).unwrap().contains(SECTION));
    }
}

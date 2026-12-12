//! Personal settings of one person in one project: `<project>/.ax/settings.json`.
//!
//! `ax.json` is shared through git; a budget, its reset and the context token
//! budget are one person's choices. They live in the git-ignored `.ax/` folder
//! and win over `ax.json`. The first write of such a key moves every personal
//! key out of `ax.json` into the local file. A folder without `.ax/` has no
//! local file, and writes go to `ax.json` as before.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// File name of the local settings inside the project's `.ax/` folder.
pub const LOCAL_SETTINGS_FILENAME: &str = "settings.json";

/// The personal keys, as `section.key` paths; `budget` is the whole section.
pub const PERSONAL_KEYS: &[&str] = &["budget", "agent.budgetMode", "context.budgetTokens"];

/// Where a setting's value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingSource {
    /// `<project>/.ax/settings.json`
    Local,
    /// The project's `ax.json`
    Project,
    /// Not set: the default applies (or `~/.ax/config.json`, for the budget)
    Default,
}

impl SettingSource {
    pub fn label(self) -> &'static str {
        match self {
            SettingSource::Local => ".ax/settings.json",
            SettingSource::Project => "ax.json",
            SettingSource::Default => "default",
        }
    }
}

/// `<root>/.ax/settings.json`, or `None` when `root` has no `.ax/` folder.
pub fn local_settings_path(root: &Path) -> Option<PathBuf> {
    let ax = root.join(".ax");
    ax.is_dir().then(|| ax.join(LOCAL_SETTINGS_FILENAME))
}

fn read_object(path: &Path) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    match crate::budget::parse_config_json(text.as_bytes()).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

/// The local settings of `root` (empty when there are none).
pub fn read_local(root: &Path) -> Map<String, Value> {
    local_settings_path(root)
        .and_then(|p| read_object(&p))
        .unwrap_or_default()
}

fn split(key: &str) -> (&str, Option<&str>) {
    match key.split_once('.') {
        Some((section, field)) => (section, Some(field)),
        None => (key, None),
    }
}

fn get_key<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    let (section, field) = split(key);
    let value = obj.get(section)?;
    match field {
        Some(field) => value.as_object()?.get(field),
        None => Some(value),
    }
}

/// Lays the personal keys of `local` over `project`: a field of `budget` set
/// locally replaces that field, every other field of `ax.json` stays.
pub fn overlay(project: &mut Map<String, Value>, local: &Map<String, Value>) {
    for key in PERSONAL_KEYS {
        let Some(value) = get_key(local, key) else {
            continue;
        };
        let (section, field) = split(key);
        let entry = project
            .entry(section.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        let target = entry.as_object_mut().expect("object");
        match (field, value) {
            (Some(field), value) => {
                target.insert(field.to_string(), value.clone());
            }
            (None, Value::Object(fields)) => {
                for (name, v) in fields {
                    target.insert(name.clone(), v.clone());
                }
            }
            (None, value) => *entry = value.clone(),
        }
    }
}

/// `ax.json` as the code that reads it should see it: with the local settings
/// laid over it. `None` when neither file exists. An `ax.json` that does not
/// parse is returned as it is, so its reader can name the problem.
pub fn merged_project_json(root: &Path) -> Option<String> {
    let project_text = std::fs::read_to_string(root.join("ax.json")).ok();
    let local = read_local(root);
    if local.is_empty() {
        return project_text;
    }
    let mut project = match &project_text {
        Some(text) => match crate::budget::parse_config_json(text.as_bytes()) {
            Ok(Value::Object(map)) => map,
            _ => return project_text,
        },
        None => Map::new(),
    };
    overlay(&mut project, &local);
    serde_json::to_string(&Value::Object(project)).ok()
}

/// Where the value of `key` (a [`PERSONAL_KEYS`] path, or a field below `budget`
/// such as `budget.resetAt`) comes from for `root`.
pub fn source_of(root: &Path, key: &str) -> SettingSource {
    if get_key(&read_local(root), key).is_some() {
        return SettingSource::Local;
    }
    let project = std::fs::read_to_string(root.join("ax.json"))
        .ok()
        .and_then(|t| crate::budget::parse_config_json(t.as_bytes()).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    if get_key(&project, key).is_some() {
        SettingSource::Project
    } else {
        SettingSource::Default
    }
}

/// Changes personal settings of `root`. With a local file available, every
/// personal key still in `ax.json` moves into it first (other keys of `ax.json`
/// stay), then `edit` runs on the local settings. Without one, `edit` runs on
/// `ax.json`. Returns the file that was written.
pub fn edit_personal<F>(root: &Path, edit: F) -> Result<PathBuf, String>
where
    F: FnOnce(&mut Map<String, Value>) -> Result<(), String>,
{
    let Some(local_path) = local_settings_path(root) else {
        let path = root.join("ax.json");
        crate::budget::edit_json_file(&path, edit)?;
        return Ok(path);
    };
    let project_path = root.join("ax.json");
    let mut moved = Map::new();
    if project_path.is_file() {
        crate::budget::edit_json_file(&project_path, |project| {
            take_personal(project, &mut moved);
            Ok(())
        })?;
    }
    crate::budget::edit_json_file(&local_path, |local| {
        // What the local file already holds wins over the copy from ax.json.
        let mut merged = moved;
        overlay(&mut merged, local);
        for (k, v) in merged {
            local.insert(k, v);
        }
        edit(local)
    })?;
    Ok(local_path)
}

/// Moves the personal keys of `project` into `into`; an emptied section goes.
fn take_personal(project: &mut Map<String, Value>, into: &mut Map<String, Value>) {
    for key in PERSONAL_KEYS {
        let (section, field) = split(key);
        match field {
            None => {
                if let Some(value) = project.remove(section) {
                    into.insert(section.to_string(), value);
                }
            }
            Some(field) => {
                let Some(obj) = project.get_mut(section).and_then(Value::as_object_mut) else {
                    continue;
                };
                let Some(value) = obj.remove(field) else {
                    continue;
                };
                if obj.is_empty() {
                    project.remove(section);
                }
                into.entry(section.to_string())
                    .or_insert_with(|| Value::Object(Map::new()))
                    .as_object_mut()
                    .map(|o| o.insert(field.to_string(), value));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        dir
    }

    fn read(path: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn local_settings_win_over_ax_json_and_other_keys_stay() {
        let dir = project();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"name":"shared","budget":{"monthly":100,"currency":"EUR"},"context":{"budgetTokens":4000,"memoryTokens":500}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join(".ax/settings.json"),
            r#"{"budget":{"monthly":250},"context":{"budgetTokens":9000}}"#,
        )
        .unwrap();
        let merged: Value =
            serde_json::from_str(&merged_project_json(dir.path()).unwrap()).unwrap();
        assert_eq!(merged["budget"]["monthly"], json!(250));
        assert_eq!(merged["budget"]["currency"], json!("EUR"));
        assert_eq!(merged["context"]["budgetTokens"], json!(9000));
        assert_eq!(merged["context"]["memoryTokens"], json!(500));
        assert_eq!(merged["name"], json!("shared"));
        assert_eq!(
            source_of(dir.path(), "context.budgetTokens"),
            SettingSource::Local
        );
        assert_eq!(
            source_of(dir.path(), "budget.currency"),
            SettingSource::Project
        );
        assert_eq!(
            source_of(dir.path(), "agent.budgetMode"),
            SettingSource::Default
        );

        let settings = crate::budget::load_settings(Some(dir.path()));
        assert_eq!(settings.context_budget_tokens, Some(9000));
    }

    #[test]
    fn the_first_write_moves_personal_keys_out_of_ax_json() {
        let dir = project();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"name":"shared","budget":{"monthly":100,"resetAt":5},"context":{"budgetTokens":4000,"memoryTokens":500}}"#,
        )
        .unwrap();
        let written = crate::budget::save_project_context_budget(dir.path(), 8000).unwrap();
        assert_eq!(written, dir.path().join(".ax/settings.json"));
        let shared = read(&dir.path().join("ax.json"));
        assert_eq!(
            shared,
            json!({"name":"shared","context":{"memoryTokens":500}})
        );
        let local = read(&written);
        assert_eq!(local["budget"], json!({"monthly":100,"resetAt":5}));
        assert_eq!(local["context"]["budgetTokens"], json!(8000));
        // A second write is a plain local write.
        crate::budget::save_project_budget_reset(dir.path(), None).unwrap();
        let local = read(&written);
        assert_eq!(local["budget"], json!({"monthly":100}));
        assert_eq!(read(&dir.path().join("ax.json"))["name"], json!("shared"));
    }

    #[test]
    fn a_folder_without_ax_keeps_writing_ax_json() {
        let dir = tempfile::tempdir().unwrap();
        let written = crate::budget::save_project_context_budget(dir.path(), 8000).unwrap();
        assert_eq!(written, dir.path().join("ax.json"));
        assert!(!dir.path().join(".ax").exists());
        assert_eq!(read(&written)["context"]["budgetTokens"], json!(8000));
    }
}

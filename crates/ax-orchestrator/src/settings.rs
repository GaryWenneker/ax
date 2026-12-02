//! The `orchestration.enabled` switch. Off unless the machine turns it on.

use std::path::Path;

/// `None`: the file does not set the switch. A value that cannot be read
/// counts as `false` and is named in `notes`.
fn read(label: &str, text: Option<&str>, notes: &mut Vec<String>) -> Option<bool> {
    let text = text?;
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        notes.push(format!(
            "{label}: not valid JSON, so orchestration.enabled is off"
        ));
        return Some(false);
    };
    let section = value.get("orchestration")?;
    match section.as_object().map(|object| object.get("enabled")) {
        Some(None) => None,
        Some(Some(serde_json::Value::Bool(enabled))) => Some(*enabled),
        _ => {
            notes.push(format!(
                "{label}: orchestration.enabled must be true or false; it is off"
            ));
            Some(false)
        }
    }
}

/// On only when the machine config says `true` and the project does not say
/// `false`. A project cannot turn it on. Returns the notes for ignored values.
pub fn orchestration_enabled_from(
    global_json: Option<&str>,
    project_json: Option<&str>,
) -> (bool, Vec<String>) {
    let mut notes = Vec::new();
    let global = read("global config", global_json, &mut notes);
    let project = read("ax.json", project_json, &mut notes);
    (global == Some(true) && project != Some(false), notes)
}

/// Reads the machine config file and the project's `ax.json`. A file that is
/// missing or unreadable sets nothing.
pub fn orchestration_enabled(global_config: Option<&Path>, project_root: Option<&Path>) -> bool {
    let global = global_config.and_then(|path| std::fs::read_to_string(path).ok());
    let project = project_root.and_then(|root| std::fs::read_to_string(root.join("ax.json")).ok());
    orchestration_enabled_from(global.as_deref(), project.as_deref()).0
}

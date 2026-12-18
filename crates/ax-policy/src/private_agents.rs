//! Personal agents: the user's own agents, kept in ax next to the private
//! rules and skills (`~/.ax/private_policy/agents/<name>.md`, scope
//! `private_user`) (T-015, F-040).
//!
//! The files are the truth: a private agent is read from its file on every
//! listing and never stored in a project database, so it is the same in every
//! project and never reaches a repository. An agent that lists a host in
//! `exportTo` gets a generated copy there (GitHub Copilot:
//! `~/.copilot/agents/<name>.agent.md`); a new agent saved while GitHub
//! Copilot is used on this computer is exported to it unless it says
//! otherwise. A private agent never goes to `.github/agents`.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::agent_export::is_symlink;
use crate::agents::{is_valid_agent_name, serialize_agent, AgentFrontmatter, PolicyAgent};
use crate::host_export::{self, HostFile, EXPORT_TO_KEY, HOST_COPILOT};
use crate::parse::{format_validation, split_frontmatter};
use crate::types::PolicySkip;

/// The scope of a personal agent.
pub const PRIVATE_SCOPE: &str = "private_user";
const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// `~/.ax/private_policy/agents`.
pub fn private_agents_dir(home: &Path) -> PathBuf {
    host_export::private_policy_dir(home).join("agents")
}

fn agent_path(home: &Path, name: &str) -> PathBuf {
    private_agents_dir(home).join(format!("{name}.md"))
}

/// How a private agent's file is shown.
pub fn shown_path(name: &str) -> String {
    format!("~/.ax/private_policy/agents/{name}.md")
}

/// One personal agent, read from its file.
#[derive(Debug, Clone, PartialEq)]
pub struct PrivateAgent {
    pub agent: PolicyAgent,
    /// `~/.ax/private_policy/agents/<name>.md`.
    pub path: String,
    /// Its host copies and their state.
    pub exports: Vec<HostFile>,
}

/// Parse a private agent file: the frontmatter of an agent, with scope
/// `private_user` (or none) instead of `project`.
pub fn parse_private_agent(raw: &str) -> Result<(AgentFrontmatter, String), String> {
    let (yaml, body) = split_frontmatter(raw).map_err(|e| format_validation(&e))?;
    let value: serde_yaml::Value =
        serde_yaml::from_str(&yaml).map_err(|e| format!("frontmatter: {e}"))?;
    let mut json = serde_json::to_value(&value).map_err(|e| format!("frontmatter: {e}"))?;
    let map = json
        .as_object_mut()
        .ok_or("frontmatter must be a list of keys")?;
    match map.remove("scope") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s == PRIVATE_SCOPE => {}
        Some(other) => {
            return Err(format!(
                "scope must be {PRIVATE_SCOPE} in the private agents folder, not {other}"
            ))
        }
    }
    let mut fm = AgentFrontmatter::from_json(&json)?;
    fm.scope = PRIVATE_SCOPE.into();
    Ok((fm, body))
}

/// The text of a private agent file.
pub fn serialize_private_agent(fm: &AgentFrontmatter, body: &str) -> String {
    let mut fm = fm.clone();
    fm.scope = PRIVATE_SCOPE.into();
    serialize_agent(&fm, body, true)
}

fn read_one(home: &Path, path: &Path, name: &str) -> Result<PrivateAgent, String> {
    if is_symlink(path) {
        return Err("a symbolic link; ax does not follow it".into());
    }
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > MAX_FILE_BYTES {
        return Err("the file is larger than 1 MB".into());
    }
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let (frontmatter, body) = parse_private_agent(&raw)?;
    if frontmatter.name != name {
        return Err(format!(
            "name '{}' does not match the file name",
            frontmatter.name
        ));
    }
    let exports = host_export::private_agent_exports(home, name, &raw);
    Ok(PrivateAgent {
        agent: PolicyAgent {
            frontmatter,
            body,
            raw,
            source_path: path.to_string_lossy().into_owned(),
            export_hash: None,
        },
        path: shown_path(name),
        exports,
    })
}

/// Every personal agent, by name, and the files that could not be used.
pub fn list_private_agents(home: &Path) -> (Vec<PrivateAgent>, Vec<PolicySkip>) {
    let dir = private_agents_dir(home);
    let mut agents = Vec::new();
    let mut skipped = Vec::new();
    if is_symlink(&dir) {
        skipped.push(PolicySkip {
            path: "~/.ax/private_policy/agents".into(),
            reason: "a symbolic link; ax does not follow it".into(),
            kept: false,
        });
        return (agents, skipped);
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return (agents, skipped);
    };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    for path in files {
        if path.extension().and_then(|e| e.to_str()) != Some("md") || path.is_dir() {
            continue;
        }
        let Some(name) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        match read_one(home, &path, &name) {
            Ok(agent) => agents.push(agent),
            Err(reason) => skipped.push(PolicySkip {
                path: shown_path(&name),
                reason,
                kept: false,
            }),
        }
    }
    (agents, skipped)
}

/// One personal agent by name.
pub fn get_private_agent(home: &Path, name: &str) -> Result<Option<PrivateAgent>, String> {
    if !is_valid_agent_name(name) {
        return Err(crate::agents::AGENT_NAME_RULE.into());
    }
    let path = agent_path(home, name);
    if !path.exists() && !is_symlink(&path) {
        return Ok(None);
    }
    read_one(home, &path, name).map(Some)
}

/// What a save of a personal agent did.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedPrivateAgent {
    pub agent: PrivateAgent,
    pub created: bool,
    /// The host copies written or removed.
    pub exports: Vec<HostFile>,
}

/// Save a personal agent and write its host copies. A new agent without an
/// `exportTo` key is exported to GitHub Copilot when Copilot is used here.
pub fn save_private_agent(
    home: &Path,
    mut frontmatter: AgentFrontmatter,
    body: &str,
) -> Result<SavedPrivateAgent, String> {
    let name = frontmatter.name.clone();
    if !is_valid_agent_name(&name) {
        return Err(crate::agents::AGENT_NAME_RULE.into());
    }
    let path = agent_path(home, &name);
    if is_symlink(&path) || is_symlink(&private_agents_dir(home)) {
        return Err(format!(
            "{} is a symbolic link; ax does not follow it",
            shown_path(&name)
        ));
    }
    let created = !path.exists();
    if !frontmatter.properties.contains_key(EXPORT_TO_KEY) {
        if created {
            if host_export::copilot_detected(home) {
                frontmatter
                    .properties
                    .insert(EXPORT_TO_KEY.into(), json!([HOST_COPILOT]));
            }
        } else if let Some(hosts) = get_private_agent(home, &name)
            .ok()
            .flatten()
            .and_then(|old| old.agent.frontmatter.properties.get(EXPORT_TO_KEY).cloned())
        {
            // An edit that does not name the hosts keeps them; `exportTo: []`
            // takes the host copies away.
            frontmatter.properties.insert(EXPORT_TO_KEY.into(), hosts);
        }
    }
    let raw = serialize_private_agent(&frontmatter, body);
    std::fs::create_dir_all(private_agents_dir(home)).map_err(|e| e.to_string())?;
    std::fs::write(&path, raw.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", shown_path(&name)))?;
    let exports = host_export::sync_private_agent(home, &name);
    let agent = read_one(home, &path, &name)?;
    Ok(SavedPrivateAgent {
        agent,
        created,
        exports,
    })
}

/// Switch a personal agent on or off. An agent that is off has no host copy.
pub fn set_private_agent_enabled(
    home: &Path,
    name: &str,
    enabled: bool,
) -> Result<Option<SavedPrivateAgent>, String> {
    let Some(current) = get_private_agent(home, name)? else {
        return Ok(None);
    };
    let mut fm = current.agent.frontmatter.clone();
    fm.enabled = enabled;
    save_private_agent(home, fm, &current.agent.body).map(Some)
}

/// Delete a personal agent: its file goes to `~/.ax/backups/host-import/`
/// first, and its generated host copies are removed.
pub fn delete_private_agent(home: &Path, name: &str) -> Result<Option<Vec<HostFile>>, String> {
    if !is_valid_agent_name(name) {
        return Err(crate::agents::AGENT_NAME_RULE.into());
    }
    let path = agent_path(home, name);
    if !path.is_file() || is_symlink(&path) {
        return Ok(None);
    }
    host_export::backup(home, &path, &host_export::stamp())?;
    std::fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", shown_path(name)))?;
    Ok(Some(host_export::sync_private_agent(home, name)))
}

/// The host a personal folder of found agents belongs to: its agents are
/// exported back there after an import.
pub fn host_of_source(source: &str) -> Option<&'static str> {
    match source {
        crate::agent_discovery::SOURCE_COPILOT_USER => Some(HOST_COPILOT),
        crate::agent_discovery::SOURCE_USER => Some(host_export::HOST_CLAUDE),
        _ => None,
    }
}

/// Whether a found file is one of the user's own agents (not a project's).
pub fn is_personal_source(source: &str) -> bool {
    host_of_source(source).is_some()
}

/// Import a personal agent the listing found (`~/.copilot/agents`,
/// `~/.claude/agents`) as a personal agent: it stays private instead of
/// becoming a project agent (T-015). The original is backed up and replaced by
/// the copy ax generates from the private file, so the host keeps seeing it
/// and there is one hand-written copy only.
pub fn import_found_private(
    home: &Path,
    read: crate::agent_discovery::FoundRead,
    replace: bool,
) -> Result<SavedPrivateAgent, String> {
    let name = read.frontmatter.name.clone();
    if !replace && get_private_agent(home, &name)?.is_some() {
        return Err(format!(
            "exists: personal agent {name} is stored already; pass another name, or replace: true"
        ));
    }
    let mut fm = read.frontmatter.clone();
    if let Some(host) = host_of_source(&read.found.source) {
        fm.properties.insert(EXPORT_TO_KEY.into(), json!([host]));
    }
    host_export::backup(home, &read.file, &host_export::stamp())?;
    // Written before the original goes: a failure keeps the original.
    let raw = serialize_private_agent(&fm, &read.body);
    std::fs::create_dir_all(private_agents_dir(home)).map_err(|e| e.to_string())?;
    let path = agent_path(home, &name);
    std::fs::write(&path, raw.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", shown_path(&name)))?;
    if std::fs::read(&read.file).is_ok_and(|now| now == read.bytes) {
        let _ = std::fs::remove_file(&read.file);
    }
    let exports = host_export::sync_private_agent(home, &name);
    let agent = read_one(home, &path, &name)?;
    Ok(SavedPrivateAgent {
        agent,
        created: true,
        exports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn fm(name: &str) -> AgentFrontmatter {
        AgentFrontmatter::from_json(&json!({"name": name, "description": "Mine"})).unwrap()
    }

    /// T-015: add, edit and delete a personal agent; its Copilot copy follows.
    #[test]
    fn a_private_agent_is_saved_exported_edited_and_deleted() {
        let home = TempDir::new().unwrap();
        let h = home.path();
        std::fs::create_dir_all(h.join(".copilot")).unwrap();
        let saved = save_private_agent(h, fm("vlk-rfr"), "Ready for review.").unwrap();
        assert!(saved.created);
        assert_eq!(saved.agent.agent.frontmatter.scope, PRIVATE_SCOPE);
        assert_eq!(saved.exports.len(), 1, "{:?}", saved.exports);
        assert_eq!(saved.exports[0].path, "~/.copilot/agents/vlk-rfr.agent.md");
        let copy = std::fs::read_to_string(h.join(".copilot/agents/vlk-rfr.agent.md")).unwrap();
        assert!(copy.contains("Ready for review."));
        assert!(host_export::is_generated(&copy));
        // Never written to a project's .github/agents.
        assert!(!h.join(".github").exists());

        let (list, problems) = list_private_agents(h);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].exports[0].state, "unchanged");

        let edited =
            save_private_agent(h, list[0].agent.frontmatter.clone(), "Now shorter.").unwrap();
        assert!(!edited.created);
        let copy = std::fs::read_to_string(h.join(".copilot/agents/vlk-rfr.agent.md")).unwrap();
        assert!(copy.contains("Now shorter."));

        let off = set_private_agent_enabled(h, "vlk-rfr", false)
            .unwrap()
            .unwrap();
        assert!(!off.agent.agent.frontmatter.enabled);
        assert!(!h.join(".copilot/agents/vlk-rfr.agent.md").exists());
        set_private_agent_enabled(h, "vlk-rfr", true).unwrap();

        let removed = delete_private_agent(h, "vlk-rfr").unwrap().unwrap();
        assert_eq!(removed[0].state, "removed");
        assert!(!h.join(".copilot/agents/vlk-rfr.agent.md").exists());
        assert!(get_private_agent(h, "vlk-rfr").unwrap().is_none());
        assert!(h.join(".ax/backups/host-import").is_dir());
    }

    /// T-015: a personal Copilot agent the listing found is imported as a
    /// personal agent, and its Copilot file becomes the generated copy.
    #[test]
    fn importing_a_personal_copilot_agent_keeps_it_private() {
        let home = TempDir::new().unwrap();
        let project = TempDir::new().unwrap();
        let h = home.path();
        let file = h.join(".copilot/agents/vlk-rfr.agent.md");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            "---\nname: vlk-rfr\ndescription: Ready for review\n---\nThis agent is private.\n",
        )
        .unwrap();
        let read = crate::agent_discovery::read_found_in(
            project.path(),
            Some(h),
            crate::agent_discovery::SOURCE_COPILOT_USER,
            "~/.copilot/agents/vlk-rfr.agent.md",
            None,
        )
        .unwrap();
        let saved = import_found_private(h, read, false).unwrap();
        assert_eq!(saved.agent.agent.frontmatter.scope, PRIVATE_SCOPE);
        assert!(h.join(".ax/private_policy/agents/vlk-rfr.md").is_file());
        assert!(!project.path().join(".agents").exists());
        let copy = std::fs::read_to_string(&file).unwrap();
        assert!(host_export::is_generated(&copy), "{copy}");
        assert!(copy.contains("This agent is private."));
        // The listing no longer offers it.
        let (private, _) = list_private_agents(h);
        let agents: Vec<PolicyAgent> = private.iter().map(|p| p.agent.clone()).collect();
        let found = crate::agent_discovery::found_agents_in(project.path(), Some(h), &agents);
        assert!(found.iter().all(|f| f.name != "vlk-rfr"), "{found:?}");
    }

    #[test]
    fn without_copilot_a_new_agent_is_kept_but_not_exported() {
        let home = TempDir::new().unwrap();
        let saved = save_private_agent(home.path(), fm("solo"), "Alone.").unwrap();
        assert!(saved.exports.is_empty());
        assert!(!home.path().join(".copilot").exists());
    }

    #[test]
    fn a_project_scope_in_the_private_folder_is_reported() {
        let home = TempDir::new().unwrap();
        let dir = private_agents_dir(home.path());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("odd.md"),
            "---\nname: odd\ndescription: d\nscope: project\n---\nx",
        )
        .unwrap();
        let (list, problems) = list_private_agents(home.path());
        assert!(list.is_empty());
        assert!(problems[0].reason.contains("scope must be private_user"));
    }
}

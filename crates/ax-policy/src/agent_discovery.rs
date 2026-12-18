//! Agent files that are on this computer but not in policy.
//!
//! Ax looks in the Claude Code folder of the project (subfolders included),
//! in the Claude Code folder of the user, in the user's personal GitHub
//! Copilot agents (`~/.copilot/agents`), and in the agent folders of other
//! clients in the project. Nothing is read through a symbolic link. A file is
//! only named here; it comes into policy when a person imports it.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::agent_export::{export_state, is_symlink, IDE_AGENTS_DIR};
use crate::agents::{
    is_valid_agent_name, parse_agent, AgentFrontmatter, PolicyAgent, AGENT_NAME_MAX_CHARS,
};
use crate::parse::split_frontmatter;

/// The source of the files in the project's own Claude Code folder.
pub const SOURCE_PROJECT: &str = "project";
/// The source of the files in the user's Claude Code folder.
pub const SOURCE_USER: &str = "user";
/// The source of the user's personal GitHub Copilot agents (`~/.copilot/agents`).
pub const SOURCE_COPILOT_USER: &str = "copilot-user";

const MAX_DEPTH: usize = 4;
const MAX_FILES_PER_FOLDER: usize = 500;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const DESCRIPTION_MAX_CHARS: usize = 200;

/// Agent folders of other clients, inside the project.
const CLIENT_FOLDERS: &[(&str, &str, &str)] = &[
    ("cursor", "Cursor", ".cursor/agents"),
    ("copilot", "GitHub Copilot", ".github/agents"),
    ("codex", "Codex", ".codex/agents"),
    ("gemini", "Gemini CLI", ".gemini/agents"),
    ("opencode", "OpenCode", ".opencode/agents"),
    ("opencode", "OpenCode", ".opencode/agent"),
    ("kiro", "Kiro", ".kiro/agents"),
    ("qwen", "Qwen Code", ".qwen/agents"),
];

/// One agent file Ax found outside policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundAgent {
    /// `project`, `user` or the id of another client.
    pub source: String,
    pub source_label: String,
    /// Inside the project, or `~/...` for the user's folder; `/` separators.
    pub path: String,
    /// The name the agent gets in policy.
    pub name: String,
    /// The name the file gives, when it cannot be used as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declared_name: Option<String>,
    pub description: String,
    /// `new` (can be imported), `conflict` (policy has another agent of this
    /// name) or `unreadable` (cannot be imported; `reason` says why).
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The file is `.claude/agents/<name>.md` and Ax can own it as it is.
    #[serde(skip)]
    pub in_place: bool,
}

/// A found file, read and ready to be stored.
#[derive(Debug, Clone)]
pub struct FoundRead {
    pub found: FoundAgent,
    pub frontmatter: AgentFrontmatter,
    pub body: String,
    /// The file on disk and the bytes that were read from it.
    pub file: PathBuf,
    pub bytes: Vec<u8>,
}

/// A name Ax accepts, made from any text: `Code Reviewer` gives `code-reviewer`.
pub fn agent_name_from(text: &str) -> String {
    let mut name = String::new();
    for c in text.trim().chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c.to_ascii_lowercase());
        } else if !name.ends_with('-') && !name.is_empty() {
            name.push('-');
        }
    }
    let mut name: String = name.chars().take(AGENT_NAME_MAX_CHARS).collect();
    while name.ends_with('-') {
        name.pop();
    }
    name
}

fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn file_stem(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    // GitHub Copilot names its files `<name>.agent.md`.
    stem.strip_suffix(".agent").unwrap_or(stem).to_string()
}

fn first_line(body: &str) -> String {
    let line = body
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    line.chars().take(DESCRIPTION_MAX_CHARS).collect()
}

/// Frontmatter and body of a file another client or a person wrote. Unlike
/// [`parse_agent`] it accepts a file without frontmatter, a name Ax has to
/// rewrite and a missing description. `name` overrides the name in the file.
pub(crate) fn read_lenient(
    text: &str,
    stem: &str,
    shown: &str,
    name: Option<&str>,
) -> Result<(AgentFrontmatter, String, Option<String>), String> {
    let (mut map, body) = match split_frontmatter(text) {
        Ok((yaml, body)) => {
            let value: serde_yaml::Value =
                serde_yaml::from_str(&yaml).map_err(|e| format!("frontmatter: {e}"))?;
            if value.is_null() {
                (Map::new(), body)
            } else {
                match serde_json::to_value(&value).map_err(|e| format!("frontmatter: {e}"))? {
                    Value::Object(map) => (map, body),
                    _ => return Err("frontmatter must be a list of keys".into()),
                }
            }
        }
        Err(_) => (Map::new(), text.trim().to_string()),
    };
    let declared = match map.get("name") {
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
        _ => stem.to_string(),
    };
    let name = match name {
        Some(name) => name.to_string(),
        None => agent_name_from(&declared),
    };
    if !is_valid_agent_name(&name) {
        return Err(format!("no usable agent name in '{declared}'"));
    }
    let renamed = (declared != name).then(|| declared.clone());
    if renamed.is_some() && !map.contains_key("displayName") {
        map.insert("displayName".into(), json!(declared));
    }
    map.insert("name".into(), json!(name));
    let described =
        matches!(map.get("description"), Some(Value::String(s)) if !s.trim().is_empty());
    if !described {
        let line = first_line(&body);
        let text = if line.is_empty() {
            format!("Imported from {shown}")
        } else {
            line
        };
        map.insert("description".into(), json!(text));
    }
    // Another client's scope or state says nothing about this project.
    if map.get("scope").is_some_and(|v| v != "project") {
        map.remove("scope");
    }
    for key in ["status", "enabled"] {
        let usable = match (key, map.get(key)) {
            (_, None) => true,
            ("enabled", Some(v)) => v.is_boolean(),
            (_, Some(v)) => v
                .as_str()
                .is_some_and(|s| crate::types::PolicyItemStatus::parse(s).is_some()),
        };
        if !usable {
            map.remove(key);
        }
    }
    map.insert("importedFrom".into(), json!(format!("file:{shown}")));
    let frontmatter = AgentFrontmatter::from_json(&Value::Object(map))?;
    Ok((frontmatter, body, renamed))
}

struct Folder {
    source: &'static str,
    label: &'static str,
    dir: PathBuf,
    /// How the folder is shown: a path in the project or `~/...`.
    shown: String,
}

fn folders(project_root: &Path, home: Option<&Path>) -> Vec<Folder> {
    let mut all = vec![Folder {
        source: SOURCE_PROJECT,
        label: "Claude Code, this project",
        dir: project_root.join(".claude").join("agents"),
        shown: IDE_AGENTS_DIR.to_string(),
    }];
    if let Some(home) = home {
        let dir = home.join(".claude").join("agents");
        // A project in the home folder itself has one Claude Code folder.
        if dir != all[0].dir {
            all.push(Folder {
                source: SOURCE_USER,
                label: "Claude Code, your user folder",
                dir,
                shown: "~/.claude/agents".to_string(),
            });
        }
    }
    if let Some(home) = home {
        // Personal Copilot agents (F-040): the user's own, not the project's.
        let dir = home.join(".copilot").join("agents");
        if !all.iter().any(|f| f.dir == dir) {
            all.push(Folder {
                source: SOURCE_COPILOT_USER,
                label: "GitHub Copilot, your personal agents",
                dir,
                shown: "~/.copilot/agents".to_string(),
            });
        }
    }
    for (source, label, rel) in CLIENT_FOLDERS {
        all.push(Folder {
            source,
            label,
            dir: rel
                .split('/')
                .fold(project_root.to_path_buf(), |p, s| p.join(s)),
            shown: (*rel).to_string(),
        });
    }
    all
}

/// The Markdown files of one folder, subfolders included, links left out.
fn files_of(folder: &Folder) -> Vec<(PathBuf, String)> {
    // Neither the folder nor the client folder above it may be a link.
    let parent_is_link = folder.dir.parent().is_some_and(is_symlink);
    if parent_is_link || is_symlink(&folder.dir) || !folder.dir.is_dir() {
        return Vec::new();
    }
    let mut files: Vec<(PathBuf, String)> = walkdir::WalkDir::new(&folder.dir)
        .follow_links(false)
        .max_depth(MAX_DEPTH)
        .sort_by_file_name()
        .into_iter()
        .flatten()
        .filter(|entry| entry.file_type().is_file())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        })
        .filter_map(|entry| {
            let rel = entry.path().strip_prefix(&folder.dir).ok()?;
            let shown = format!("{}/{}", folder.shown, slashes(rel));
            Some((entry.path().to_path_buf(), shown))
        })
        .take(MAX_FILES_PER_FOLDER)
        .collect();
    files.sort_by(|a, b| a.1.cmp(&b.1));
    files
}

fn read_file(
    folder: &Folder,
    file: &Path,
    shown: &str,
    name: Option<&str>,
) -> Result<FoundRead, String> {
    let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    if size > MAX_FILE_BYTES {
        return Err("the file is larger than 1 MB".into());
    }
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes.clone()).map_err(|_| "the file is not UTF-8 text")?;
    let stem = file_stem(file);
    // `.claude/agents/<name>.md` that Ax can read as it is stays as it is.
    let direct = folder.source == SOURCE_PROJECT && file.parent() == Some(folder.dir.as_path());
    let in_place =
        name.is_none() && direct && parse_agent(&text).is_ok_and(|(fm, _)| fm.name == stem);
    let (frontmatter, body, declared_name) = read_lenient(&text, &stem, shown, name)?;
    Ok(FoundRead {
        found: FoundAgent {
            source: folder.source.to_string(),
            source_label: folder.label.to_string(),
            path: shown.to_string(),
            name: frontmatter.name.clone(),
            declared_name,
            description: frontmatter.description.clone(),
            state: "new",
            reason: None,
            in_place,
        },
        frontmatter,
        body,
        file: file.to_path_buf(),
        bytes,
    })
}

fn imported_from(agent: &PolicyAgent) -> Option<&str> {
    agent
        .frontmatter
        .properties
        .get("importedFrom")
        .and_then(Value::as_str)
}

/// Whether policy already holds what this file says.
fn in_policy(project_root: &Path, read: &FoundRead, agents: &[PolicyAgent]) -> Option<bool> {
    let origin = format!("file:{}", read.found.path);
    // Imported from this file before: later edits in Ax do not bring it back.
    if agents.iter().any(|a| imported_from(a) == Some(&origin)) {
        return Some(true);
    }
    // A copy Ax generated from one of its agents (T-011) is that agent.
    if std::str::from_utf8(&read.bytes).is_ok_and(crate::host_export::is_generated) {
        return Some(true);
    }
    // A personal agent and a project agent may share a name: either one
    // holding this text is enough.
    if agents
        .iter()
        .any(|a| a.frontmatter.name == read.found.name && a.body.trim() == read.body.trim())
    {
        return Some(true);
    }
    let agent = agents
        .iter()
        .find(|a| a.frontmatter.name == read.found.name)?;
    let canonical = project_root.join(crate::agent_export::ide_rel_path(&read.found.name));
    if read.file == canonical {
        // The agent's own IDE copy: known when Ax wrote it, a conflict otherwise.
        let state = export_state(project_root, &read.found.name, agent.export_hash.as_deref());
        return Some(state.state == "written");
    }
    Some(agent.body.trim() == read.body.trim())
}

fn discover(project_root: &Path, home: Option<&Path>, agents: &[PolicyAgent]) -> Vec<FoundAgent> {
    let mut found = Vec::new();
    for folder in folders(project_root, home) {
        for (file, shown) in files_of(&folder) {
            match read_file(&folder, &file, &shown, None) {
                Ok(mut read) => match in_policy(project_root, &read, agents) {
                    Some(true) => {}
                    Some(false) => {
                        read.found.state = "conflict";
                        read.found.reason = Some(format!(
                            "policy has another agent named {}",
                            read.found.name
                        ));
                        found.push(read.found);
                    }
                    None => found.push(read.found),
                },
                Err(reason) => found.push(FoundAgent {
                    source: folder.source.to_string(),
                    source_label: folder.label.to_string(),
                    name: agent_name_from(&file_stem(&file)),
                    path: shown,
                    declared_name: None,
                    description: String::new(),
                    state: "unreadable",
                    reason: Some(reason),
                    in_place: false,
                }),
            }
        }
    }
    found
}

/// Every agent file on this computer that policy does not hold yet.
pub fn found_agents(project_root: &Path, agents: &[PolicyAgent]) -> Vec<FoundAgent> {
    discover(project_root, crate::paths::home_dir().as_deref(), agents)
}

/// [`found_agents`] with the home folder given.
#[cfg(test)]
pub(crate) fn found_agents_in(
    project_root: &Path,
    home: Option<&Path>,
    agents: &[PolicyAgent],
) -> Vec<FoundAgent> {
    discover(project_root, home, agents)
}

pub(crate) fn read_found_in(
    project_root: &Path,
    home: Option<&Path>,
    source: &str,
    path: &str,
    name: Option<&str>,
) -> Result<FoundRead, String> {
    if name.is_some_and(|name| !is_valid_agent_name(name)) {
        return Err(crate::agents::AGENT_NAME_RULE.into());
    }
    // Only a file the listing names is read: the path is looked up, never joined.
    for folder in folders(project_root, home) {
        if folder.source != source {
            continue;
        }
        if let Some((file, shown)) = files_of(&folder).into_iter().find(|(_, s)| s == path) {
            return read_file(&folder, &file, &shown, name).map_err(|e| format!("{shown}: {e}"));
        }
    }
    Err(format!("no agent file {path} in source {source}"))
}

/// Read one file of the listing for import. `name` gives the agent another
/// name than the file does.
pub fn read_found_agent(
    project_root: &Path,
    source: &str,
    path: &str,
    name: Option<&str>,
) -> Result<FoundRead, String> {
    read_found_in(
        project_root,
        crate::paths::home_dir().as_deref(),
        source,
        path,
        name,
    )
}

/// Where ax looks for a skill an agent names, and where a file of that name
/// sits outside ax, for the error of an agent that names a missing skill
/// (F-028). Starts with ". " so it can follow the error text.
pub fn missing_skill_hint(project_root: &Path, name: &str) -> String {
    missing_skill_hint_in(project_root, crate::paths::home_dir().as_deref(), name)
}

/// Skill folders of clients that ax does not index; `~` is the home folder.
const HOST_SKILL_FOLDERS: &[&str] = &[
    ".github/skills",
    ".claude/skills",
    ".cursor/skills",
    "~/.copilot/skills",
    "~/.agents/skills",
    "~/.claude/skills",
    "~/.cursor/skills",
];

pub(crate) fn missing_skill_hint_in(
    project_root: &Path,
    home: Option<&Path>,
    name: &str,
) -> String {
    let agents = crate::config::agents_dir_name(project_root);
    let mut text = format!(
        ". Ax looked in its policy index: {agents}/skills, .ax/policy/skills, ~/.ax/global_policy/skills, ~/.ax/private_policy/skills and the company skills in ~/.ax/global.db"
    );
    if !crate::parse::is_kebab_case(name) {
        return text;
    }
    let found: Vec<String> = HOST_SKILL_FOLDERS
        .iter()
        .filter_map(|folder| {
            let dir = match folder.strip_prefix("~/") {
                Some(rel) => home?.join(rel),
                None => project_root.join(folder),
            };
            dir.join(name)
                .join("SKILL.md")
                .is_file()
                .then(|| format!("{folder}/{name}/SKILL.md"))
        })
        .collect();
    if found.is_empty() {
        text.push_str(&format!(
            ". It is not in {} either",
            HOST_SKILL_FOLDERS.join(", ")
        ));
    } else {
        text.push_str(&format!(
            ". Found outside ax at {}: copy it to {agents}/skills/{name}/SKILL.md (or adopt it from the shared catalogue in AX Admin > Policy) and import the agent again",
            found.join(", ")
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write(root: &Path, rel: &str, text: &str) {
        let file = rel.split('/').fold(root.to_path_buf(), |p, s| p.join(s));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn agent(name: &str, body: &str, imported_from: Option<&str>) -> PolicyAgent {
        let mut fm = json!({ "name": name, "description": "d" });
        if let Some(from) = imported_from {
            fm["importedFrom"] = json!(from);
        }
        PolicyAgent {
            frontmatter: AgentFrontmatter::from_json(&fm).unwrap(),
            body: body.to_string(),
            raw: String::new(),
            source_path: String::new(),
            export_hash: None,
        }
    }

    #[test]
    fn names_are_made_usable() {
        assert_eq!(agent_name_from("Code Reviewer"), "code-reviewer");
        assert_eq!(agent_name_from("  API__Designer.v2 "), "api-designer-v2");
        assert_eq!(agent_name_from("---"), "");
        assert_eq!(agent_name_from(&"x".repeat(80)).len(), 64);
    }

    #[test]
    fn files_are_found_in_every_folder_with_a_usable_name() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let root = project.path();
        // A name Ax rewrites, in a subfolder.
        write(
            root,
            ".claude/agents/team/Code_Reviewer.md",
            "---\nname: Code Reviewer\ndescription: Reviews code\ntools: Read, Grep\n---\nYou review.",
        );
        // As Ax expects it.
        write(
            root,
            ".claude/agents/planner.md",
            "---\nname: planner\ndescription: Plans\n---\nYou plan.",
        );
        // No description and no name: both come from the file.
        write(
            root,
            ".cursor/agents/helper.md",
            "---\nmodel: fast\n---\n# Helps out\nBody.",
        );
        // No frontmatter at all.
        write(root, ".github/agents/docs.agent.md", "Write the docs.");
        write(
            home.path(),
            ".claude/agents/mine.md",
            "---\nname: mine\ndescription: My own\n---\nMine.",
        );
        // Not Markdown, and not UTF-8.
        write(root, ".claude/agents/notes.txt", "no");
        std::fs::write(root.join(".claude/agents/broken.md"), [0xff, 0xfe, 0x00]).unwrap();

        let found = discover(root, Some(home.path()), &[]);
        let by_path = |path: &str| found.iter().find(|f| f.path == path).unwrap();
        assert_eq!(found.len(), 6);

        let reviewer = by_path(".claude/agents/team/Code_Reviewer.md");
        assert_eq!(reviewer.name, "code-reviewer");
        assert_eq!(reviewer.declared_name.as_deref(), Some("Code Reviewer"));
        assert_eq!((reviewer.state, reviewer.in_place), ("new", false));

        let planner = by_path(".claude/agents/planner.md");
        assert!(planner.in_place && planner.declared_name.is_none());

        let helper = by_path(".cursor/agents/helper.md");
        assert_eq!(
            (helper.source.as_str(), helper.name.as_str()),
            ("cursor", "helper")
        );
        assert_eq!(helper.description, "Helps out");

        let docs = by_path(".github/agents/docs.agent.md");
        assert_eq!(
            (docs.name.as_str(), docs.description.as_str()),
            ("docs", "Write the docs.")
        );

        let mine = by_path("~/.claude/agents/mine.md");
        assert_eq!(mine.source, SOURCE_USER);

        let broken = by_path(".claude/agents/broken.md");
        assert_eq!(broken.state, "unreadable");
        assert_eq!(broken.reason.as_deref(), Some("the file is not UTF-8 text"));
    }

    /// F-040: personal Copilot agents in `~/.copilot/agents` are listed with
    /// a personal label, and the listing can read one for import.
    #[test]
    fn personal_copilot_agents_are_found() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        write(
            home.path(),
            ".copilot/agents/vlk-rfr.agent.md",
            "---\nname: vlk-rfr\ndescription: Ready for review\n---\nThis agent is private.",
        );
        let found = discover(project.path(), Some(home.path()), &[]);
        let mine = found
            .iter()
            .find(|f| f.path == "~/.copilot/agents/vlk-rfr.agent.md")
            .expect("the personal Copilot agent is listed");
        assert_eq!(mine.source, SOURCE_COPILOT_USER);
        assert!(
            mine.source_label.contains("personal"),
            "{}",
            mine.source_label
        );
        assert_eq!((mine.name.as_str(), mine.state), ("vlk-rfr", "new"));
        let read = read_found_in(
            project.path(),
            Some(home.path()),
            SOURCE_COPILOT_USER,
            "~/.copilot/agents/vlk-rfr.agent.md",
            None,
        )
        .unwrap();
        assert_eq!(read.frontmatter.name, "vlk-rfr");
    }

    /// F-028: the error for a missing skill names where ax looked and where a
    /// file of that name sits outside ax.
    #[test]
    fn a_missing_skill_names_where_it_was_looked_for() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let root = project.path();
        write(
            root,
            ".github/skills/agent-contract/SKILL.md",
            "---\nname: agent-contract\ndescription: d\n---\nx",
        );
        write(
            home.path(),
            ".copilot/skills/agent-contract/SKILL.md",
            "---\nname: agent-contract\ndescription: d\n---\nx",
        );
        let hint = missing_skill_hint_in(root, Some(home.path()), "agent-contract");
        assert!(hint.contains(".agents/skills"), "{hint}");
        assert!(hint.contains("~/.ax/private_policy/skills"), "{hint}");
        assert!(
            hint.contains("Found outside ax at .github/skills/agent-contract/SKILL.md, ~/.copilot/skills/agent-contract/SKILL.md"),
            "{hint}"
        );
        let none = missing_skill_hint_in(root, Some(home.path()), "nowhere");
        assert!(none.contains("It is not in .github/skills"), "{none}");
        assert!(none.contains("~/.copilot/skills"), "{none}");
    }

    #[test]
    fn a_file_policy_already_holds_is_not_offered_again() {
        let project = TempDir::new().unwrap();
        let root = project.path();
        write(
            root,
            ".cursor/agents/same.md",
            "---\nname: same\ndescription: d\n---\nBody.",
        );
        write(
            root,
            ".cursor/agents/other.md",
            "---\nname: other\ndescription: d\n---\nTheirs.",
        );
        write(
            root,
            ".cursor/agents/edited.md",
            "---\nname: edited\ndescription: d\n---\nOld.",
        );
        let agents = [
            agent("same", "Body.", None),
            agent("other", "Ours.", None),
            agent("edited", "New.", Some("file:.cursor/agents/edited.md")),
        ];
        let found = discover(root, None, &agents);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].name.as_str(), found[0].state),
            ("other", "conflict")
        );
    }

    #[test]
    fn only_a_listed_file_is_read_for_import() {
        let project = TempDir::new().unwrap();
        let root = project.path();
        write(
            root,
            ".cursor/agents/helper.md",
            "---\ndescription: Helps\n---\nBody.",
        );
        write(
            root,
            "secret.md",
            "---\nname: secret\ndescription: d\n---\nNo.",
        );
        let read = read_found_in(
            root,
            None,
            "cursor",
            ".cursor/agents/helper.md",
            Some("helper-2"),
        )
        .unwrap();
        assert_eq!(read.frontmatter.name, "helper-2");
        assert_eq!(
            read.frontmatter.properties["importedFrom"],
            "file:.cursor/agents/helper.md"
        );
        for path in [
            "secret.md",
            ".cursor/agents/../../secret.md",
            ".cursor/agents/none.md",
        ] {
            assert!(
                read_found_in(root, None, "cursor", path, None).is_err(),
                "{path}"
            );
        }
        assert!(read_found_in(
            root,
            None,
            "cursor",
            ".cursor/agents/helper.md",
            Some("Bad Name")
        )
        .is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let project = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();
        let root = project.path();
        write(
            outside.path(),
            "agents/x.md",
            "---\nname: x\ndescription: d\n---\nX.",
        );
        std::fs::create_dir_all(root.join(".cursor")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("agents"), root.join(".cursor/agents"))
            .unwrap();
        write(
            root,
            ".claude/agents/real.md",
            "---\nname: real\ndescription: d\n---\nR.",
        );
        std::os::unix::fs::symlink(
            outside.path().join("agents/x.md"),
            root.join(".claude/agents/linked.md"),
        )
        .unwrap();
        let found = discover(root, None, &[]);
        assert_eq!(
            found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["real"]
        );
    }
}

//! Agents, skills and rules that colleagues share through the repository.
//!
//! Ax reads the files that clients keep in a project (Claude Code, GitHub
//! Copilot, Cursor, Codex and ax's own folder), and for each one records the
//! format, whether it is committed (shared) or only on this computer
//! (personal), and who last changed it in git. A file in a format that does
//! not map one to one onto an ax rule, skill or agent is listed read-only with
//! the reason. Two items with the same id but a different text, or an item
//! whose text differs from the policy in ax's database, are a conflict; ax
//! never picks one of them.
//!
//! The catalogue is refreshed by `ax sync` when git `HEAD` moved (a pull, a
//! checkout, a merge) and by `ax_policy_index action=shared`. When HEAD moved
//! and policy lives in the database, the project's policy files are imported
//! again first, so a colleague's committed ax rule arrives without a manual
//! `ax policy index --force`.
//!
//! Private and inactive policy (`policy-private`, `policy-inactive`) is never
//! opened.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

use crate::parse::split_frontmatter;

pub mod resolve;

const STATE_FILE: &str = "shared-policy.json";
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_ITEMS: usize = 2000;
const BODY_MAX_CHARS: usize = 20_000;
const SKILL_DEPTH: usize = 4;

/// A rule, skill or agent found in one of the clients' folders.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SharedItem {
    /// `rule`, `skill` or `agent`.
    pub kind: String,
    /// The id ax would use: rule id, skill name or agent name.
    pub id: String,
    pub description: String,
    /// `claude`, `copilot`, `cursor`, `codex` or `ax`.
    pub format: String,
    /// The client's own name for the format, for people.
    pub format_label: String,
    /// Path inside the project, with `/`.
    pub path: String,
    /// Committed to git (shared with the team) or only on this computer.
    pub shared: bool,
    /// Whether ax can use it as an ax rule, skill or agent as it is.
    pub maps: bool,
    /// Why it is shown read-only, when it does not map one to one.
    pub read_only_reason: Option<String>,
    /// Frontmatter keys ax understands, as ax would read them.
    pub mapped: Value,
    pub body: String,
    pub hash: String,
    pub author: Option<String>,
    pub author_email: Option<String>,
    pub date: Option<String>,
    pub commit: Option<String>,
    pub subject: Option<String>,
    /// The last change in git is someone else's than this computer's git user.
    pub by_colleague: bool,
    /// When ax first saw this file (ms).
    pub first_seen: i64,
    /// When ax first saw this file's current text (ms).
    pub changed_at: i64,
    /// How it arrived: `repo` (the project's own folders), `global` (a shared
    /// folder or team repo registered in `~/.ax`) or `server` (a shared ax server).
    pub route: String,
    /// The global source or server it came from; empty for the repository.
    pub source_id: Option<String>,
    /// Its name for people, such as "Team policy" or "Server team-ax".
    pub source_name: Option<String>,
    /// Where it is: the folder of a global source or the address of a server.
    pub source_location: Option<String>,
    /// When that source was last synced (ms).
    pub synced_at: Option<i64>,
    /// The same text as the policy ax uses now: already in effect.
    pub same_as_local: bool,
}

/// One side of a conflict.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictSide {
    pub label: String,
    /// `repo`, `global`, `server` or `local` (ax's database).
    pub route: String,
    /// The side ax uses now, by precedence: ax's own policy, then the
    /// repository (committed before personal), then global, then a server.
    pub in_effect: bool,
    pub path: String,
    pub format: String,
    pub author: Option<String>,
    pub date: Option<String>,
    pub commit: Option<String>,
    pub body: String,
    /// The hash of the whole text, also when `body` is cut.
    pub hash: String,
    /// `body` was cut at the size the catalogue sends; merging it would lose the rest.
    pub truncated: bool,
}

/// Two or more texts for one id. Ax does not choose.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedConflict {
    pub kind: String,
    pub id: String,
    /// `same-id` (two files) or `overrides-local` (a file and ax's database).
    pub reason: String,
    pub summary: String,
    pub sides: Vec<ConflictSide>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeenEntry {
    hash: String,
    first_seen: i64,
    changed_at: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedState {
    version: u32,
    head: Option<String>,
    head_changed_at: Option<i64>,
    previous_head: Option<String>,
    scanned_at: i64,
    #[serde(default)]
    seen: BTreeMap<String, SeenEntry>,
    /// Conflicts a person chose to ignore: `kind:id` → the sorted hashes of
    /// its texts then. A conflict whose texts change comes back.
    #[serde(default)]
    ignored: BTreeMap<String, Vec<String>>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn state_path(project_root: &Path) -> PathBuf {
    project_root.join(".ax").join(STATE_FILE)
}

fn load_state(project_root: &Path) -> SharedState {
    std::fs::read_to_string(state_path(project_root))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_state(project_root: &Path, state: &SharedState) {
    let path = state_path(project_root);
    let Some(dir) = path.parent() else { return };
    if !dir.is_dir() {
        return;
    }
    let Ok(text) = serde_json::to_string_pretty(state) else {
        return;
    };
    let tmp = dir.join(format!(".{STATE_FILE}.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Never open private or inactive policy, wherever it sits.
fn forbidden(rel: &str) -> bool {
    rel.split('/')
        .any(|part| part == "policy-private" || part == "policy-inactive")
}

fn normalized(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_string()
}

fn body_hash(text: &str) -> String {
    crate::revisions::content_hash(&normalized(text))
}

fn clip(text: &str) -> String {
    if text.chars().count() <= BODY_MAX_CHARS {
        return text.to_string();
    }
    let mut out: String = text.chars().take(BODY_MAX_CHARS).collect();
    out.push_str("\n…");
    out
}

fn git(project_root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(project_root)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Current `HEAD` commit, or `None` outside git.
pub fn head(project_root: &Path) -> Option<String> {
    git(project_root, &["rev-parse", "--verify", "-q", "HEAD"]).map(|s| s.trim().to_string())
}

/// The folders and files clients keep agents, skills and rules in, relative
/// to the project root.
fn sources(project_root: &Path) -> Vec<(String, Source)> {
    let agents = crate::config::agents_dir_name(project_root);
    vec![
        (".claude/agents".into(), Source::Agents("claude")),
        (".claude/skills".into(), Source::Skills("claude")),
        (".github/agents".into(), Source::Agents("copilot")),
        (".github/skills".into(), Source::Skills("copilot")),
        (".github/instructions".into(), Source::CopilotInstructions),
        (
            ".github/copilot-instructions.md".into(),
            Source::CopilotFile,
        ),
        (".cursor/rules".into(), Source::CursorRules),
        (".cursor/agents".into(), Source::Agents("cursor")),
        (".cursor/skills".into(), Source::Skills("cursor")),
        (".codex/agents".into(), Source::Agents("codex")),
        ("AGENTS.md".into(), Source::AgentsMd),
        (format!("{agents}/rules"), Source::AxRules),
        (format!("{agents}/skills"), Source::Skills("ax")),
        (format!("{agents}/agents"), Source::Agents("ax")),
    ]
}

#[derive(Debug, Clone, Copy)]
enum Source {
    Agents(&'static str),
    Skills(&'static str),
    CopilotInstructions,
    CopilotFile,
    CursorRules,
    AgentsMd,
    AxRules,
}

fn format_label(format: &str) -> &'static str {
    match format {
        "claude" => "Claude Code",
        "copilot" => "GitHub Copilot",
        "cursor" => "Cursor",
        "codex" => "Codex",
        _ => "ax",
    }
}

/// Files under `rel` (a file or a folder), not through links, sorted.
fn files_under(project_root: &Path, rel: &str, depth: usize) -> Vec<String> {
    let root = project_root.join(rel);
    let Ok(meta) = std::fs::symlink_metadata(&root) else {
        return Vec::new();
    };
    if meta.file_type().is_symlink() {
        return Vec::new();
    }
    if meta.is_file() {
        return vec![rel.to_string()];
    }
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(&root)
        .follow_links(false)
        .max_depth(depth)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            name != "policy-private" && name != "policy-inactive"
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        if let Ok(r) = entry.path().strip_prefix(project_root) {
            let r = r.to_string_lossy().replace('\\', "/");
            if !forbidden(&r) {
                out.push(r);
            }
        }
    }
    out
}

/// The files ax itself writes into Cursor's folder at `ax init`: ax's own bootstrap, not team policy.
const AX_BOOTSTRAP_RULES: &[&str] = &[
    ".cursor/rules/ax.mdc",
    ".cursor/rules/ax-agent-workflow.mdc",
    ".cursor/rules/mcp-callmcp-shape.mdc",
];

/// The text without the block ax keeps up to date in shared files
/// (`<!-- AX_START -->` … `<!-- AX_END -->`).
fn without_ax_block(raw: &str) -> String {
    let (Some(start), Some(end)) = (raw.find("<!-- AX_START -->"), raw.find("<!-- AX_END -->"))
    else {
        return raw.to_string();
    };
    if end < start {
        return raw.to_string();
    }
    let mut out = raw[..start].to_string();
    out.push_str(&raw[end + "<!-- AX_END -->".len()..]);
    out
}

fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn stem(rel: &str) -> String {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let name = name
        .strip_suffix(".instructions.md")
        .or_else(|| name.strip_suffix(".agent.md"))
        .unwrap_or(name);
    match name.rsplit_once('.') {
        Some((base, _)) if !base.is_empty() => base.to_string(),
        _ => name.to_string(),
    }
}

/// Frontmatter as a YAML mapping, and the body. A file without frontmatter
/// is all body.
fn front(raw: &str) -> (serde_yaml::Mapping, String) {
    match split_frontmatter(raw) {
        Ok((yaml, body)) => {
            let map = serde_yaml::from_str::<serde_yaml::Value>(&yaml)
                .ok()
                .and_then(|v| v.as_mapping().cloned())
                .unwrap_or_default();
            (map, body)
        }
        Err(_) => (serde_yaml::Mapping::new(), raw.to_string()),
    }
}

fn text_of(map: &serde_yaml::Mapping, key: &str) -> Option<String> {
    map.get(key).and_then(|v| match v {
        serde_yaml::Value::String(s) => Some(s.trim().to_string()),
        serde_yaml::Value::Bool(b) => Some(b.to_string()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn list_of(map: &serde_yaml::Mapping, key: &str) -> Vec<String> {
    match map.get(key) {
        Some(serde_yaml::Value::String(s)) => s
            .split(',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect(),
        Some(serde_yaml::Value::Sequence(seq)) => seq
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
            .filter(|p| !p.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn keys(map: &serde_yaml::Mapping) -> Vec<String> {
    map.keys()
        .filter_map(|k| k.as_str().map(str::to_string))
        .collect()
}

fn unknown_keys(map: &serde_yaml::Mapping, known: &[&str]) -> Vec<String> {
    keys(map)
        .into_iter()
        .filter(|k| !known.contains(&k.as_str()))
        .collect()
}

struct Parsed {
    kind: &'static str,
    id: String,
    description: String,
    format: &'static str,
    mapped: Value,
    body: String,
    read_only: Option<String>,
}

const SKILL_KEYS: &[&str] = &[
    "name",
    "description",
    "triggers",
    "tags",
    "priority",
    "status",
    "scope",
    "context_task",
    "contextTask",
    "license",
    "metadata",
];
const AGENT_KEYS: &[&str] = &[
    "name",
    "description",
    "model",
    "tools",
    "maxTurns",
    "max_turns",
    "enabled",
    "status",
    "scope",
    "color",
];

fn parse_item(rel: &str, raw: &str, source: Source) -> Option<Parsed> {
    let (map, body) = front(raw);
    let description = text_of(&map, "description").unwrap_or_default();
    match source {
        Source::CursorRules => {
            if !rel.ends_with(".mdc") && !rel.ends_with(".md") {
                return None;
            }
            let always = text_of(&map, "alwaysApply").as_deref() == Some("true");
            let globs = list_of(&map, "globs");
            Some(Parsed {
                kind: "rule",
                id: stem(rel),
                description,
                format: "cursor",
                mapped: json!({"alwaysApply": always, "globs": globs}),
                body,
                read_only: None,
            })
        }
        Source::CopilotFile => Some(Parsed {
            kind: "rule",
            id: "copilot-instructions".into(),
            description: "Repository-wide instructions for GitHub Copilot".into(),
            format: "copilot",
            mapped: json!({"alwaysApply": true, "globs": []}),
            body,
            read_only: None,
        }),
        Source::CopilotInstructions => {
            if !rel.ends_with(".instructions.md") {
                return None;
            }
            let globs = list_of(&map, "applyTo");
            let always = globs.is_empty() || globs.iter().any(|g| g == "**" || g == "**/*");
            let extra = unknown_keys(&map, &["applyTo", "description", "excludeAgent"]);
            Some(Parsed {
                kind: "rule",
                id: stem(rel),
                description,
                format: "copilot",
                mapped: json!({"alwaysApply": always, "globs": if always { Vec::new() } else { globs }}),
                body,
                read_only: (!extra.is_empty()).then(|| {
                    format!(
                        "Copilot keys ax rules do not have: {}",
                        extra.join(", ")
                    )
                }),
            })
        }
        Source::AgentsMd => Some(Parsed {
            kind: "rule",
            id: "agents-md".into(),
            description: "Instructions for coding agents (AGENTS.md)".into(),
            format: "codex",
            mapped: json!({"alwaysApply": true, "globs": []}),
            body: raw.to_string(),
            read_only: Some(
                "AGENTS.md applies to its folder and everything below it, and nested AGENTS.md files add to it; an ax rule has no folder inheritance, so ax shows it as it is".into(),
            ),
        }),
        Source::AxRules => {
            if !rel.ends_with(".mdc") && !rel.ends_with(".md") {
                return None;
            }
            let id = text_of(&map, "id").unwrap_or_else(|| stem(rel));
            Some(Parsed {
                kind: "rule",
                id,
                description,
                format: "ax",
                mapped: json!({
                    "alwaysApply": text_of(&map, "alwaysApply").as_deref() == Some("true"),
                    "globs": list_of(&map, "globs"),
                    "level": text_of(&map, "level"),
                }),
                body,
                read_only: None,
            })
        }
        Source::Skills(format) => {
            if !rel.ends_with("/SKILL.md") {
                return None;
            }
            let folder = rel.trim_end_matches("/SKILL.md");
            let id = text_of(&map, "name").unwrap_or_else(|| stem(folder));
            let extra = unknown_keys(&map, SKILL_KEYS);
            Some(Parsed {
                kind: "skill",
                id,
                description,
                format,
                mapped: json!({"triggers": list_of(&map, "triggers")}),
                body,
                read_only: (!extra.is_empty()).then(|| {
                    format!(
                        "{} skill keys ax skills do not have: {}",
                        format_label(format),
                        extra.join(", ")
                    )
                }),
            })
        }
        Source::Agents(format) => {
            if rel.ends_with(".toml") {
                return Some(Parsed {
                    kind: "agent",
                    id: stem(rel),
                    description: toml_description(raw),
                    format,
                    mapped: json!({}),
                    body: raw.to_string(),
                    read_only: Some(
                        "A Codex agent is a TOML profile (model, sandbox, approval policy); an ax agent is Markdown with a prompt, so ax shows it as it is".into(),
                    ),
                });
            }
            if !rel.ends_with(".md") {
                return None;
            }
            let id = text_of(&map, "name").unwrap_or_else(|| stem(rel));
            let extra = unknown_keys(&map, AGENT_KEYS);
            let read_only = if !extra.is_empty() {
                Some(format!(
                    "{} agent keys ax agents do not have: {}",
                    format_label(format),
                    extra.join(", ")
                ))
            } else if !crate::agents::is_valid_agent_name(&id) {
                Some(format!("`{id}` is not a valid ax agent name"))
            } else {
                None
            };
            Some(Parsed {
                kind: "agent",
                id,
                description,
                format,
                mapped: json!({
                    "model": text_of(&map, "model"),
                    "tools": list_of(&map, "tools"),
                }),
                body,
                read_only,
            })
        }
    }
}

fn toml_description(raw: &str) -> String {
    raw.lines()
        .find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == "description").then(|| value.trim().trim_matches('"').to_string())
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Default)]
struct Provenance {
    commit: String,
    author: String,
    email: String,
    date: String,
    subject: String,
}

/// Last commit per path, from one `git log` over the given paths.
fn provenance(project_root: &Path, paths: &[String]) -> HashMap<String, Provenance> {
    let mut out = HashMap::new();
    if paths.is_empty() {
        return out;
    }
    let mut args = vec![
        "log",
        "-n",
        "5000",
        "--format=%x1e%H%x1f%an%x1f%ae%x1f%aI%x1f%s",
        "--name-only",
        "--no-renames",
        "--",
    ];
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    args.extend(refs);
    let Some(text) = git(project_root, &args) else {
        return out;
    };
    let wanted: HashSet<&str> = paths.iter().map(String::as_str).collect();
    for record in text.split('\u{1e}').skip(1) {
        let mut lines = record.lines();
        let Some(head) = lines.next() else { continue };
        let parts: Vec<&str> = head.split('\u{1f}').collect();
        if parts.len() < 5 {
            continue;
        }
        let info = Provenance {
            commit: parts[0].to_string(),
            author: parts[1].to_string(),
            email: parts[2].to_string(),
            date: parts[3].to_string(),
            subject: parts[4].to_string(),
        };
        for name in lines.map(str::trim).filter(|l| !l.is_empty()) {
            if wanted.contains(name) && !out.contains_key(name) {
                out.insert(name.to_string(), info.clone());
            }
        }
    }
    out
}

fn tracked(project_root: &Path, paths: &[String]) -> Option<HashSet<String>> {
    if paths.is_empty() {
        return Some(HashSet::new());
    }
    let mut args = vec!["ls-files", "-z", "--"];
    args.extend(paths.iter().map(String::as_str));
    let text = git(project_root, &args)?;
    Some(
        text.split('\0')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// Where a scanned folder sits among the routes.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    /// `repo`, `global` or `server`.
    pub route: String,
    pub source_id: Option<String>,
    pub source_name: Option<String>,
    pub source_location: Option<String>,
    pub synced_at: Option<i64>,
}

impl Origin {
    fn repo() -> Self {
        Self {
            route: "repo".into(),
            ..Self::default()
        }
    }
}

/// Every item in the clients' folders, with git provenance. Does not touch
/// the catalogue state.
pub fn scan(project_root: &Path) -> Vec<SharedItem> {
    scan_at(project_root, sources(project_root), &Origin::repo())
}

/// The folders of a shared global location: the clients' folders, as in a
/// project, and also plain `rules/`, `skills/` and `agents/` in ax's format.
fn global_layout(root: &Path) -> Vec<(String, Source)> {
    let mut list = sources(root);
    list.push(("rules".into(), Source::AxRules));
    list.push(("skills".into(), Source::Skills("ax")));
    list.push(("agents".into(), Source::Agents("ax")));
    list
}

/// Every item of a shared global location. Everything in it counts as shared.
pub fn scan_global(root: &Path, origin: &Origin) -> Vec<SharedItem> {
    scan_at(root, global_layout(root), origin)
}

/// The raw text of a file in a shared global location, for adopting it.
/// `None` for a path outside the location, a link, private or inactive policy.
pub fn global_file(root: &Path, rel: &str) -> Option<String> {
    if rel.is_empty()
        || forbidden(rel)
        || rel.starts_with('/')
        || rel.split('/').any(|p| p == ".." || p.is_empty())
    {
        return None;
    }
    read_small(&root.join(rel))
}

fn scan_at(project_root: &Path, list: Vec<(String, Source)>, origin: &Origin) -> Vec<SharedItem> {
    let repo = origin.route == "repo";
    let mut found: Vec<(String, Parsed)> = Vec::new();
    for (rel, source) in list {
        let depth = match source {
            Source::Skills(_) => SKILL_DEPTH,
            _ => 2,
        };
        for file in files_under(project_root, &rel, depth) {
            if found.len() >= MAX_ITEMS {
                break;
            }
            if found.iter().any(|(p, _)| p == &file) {
                continue;
            }
            if AX_BOOTSTRAP_RULES.contains(&file.as_str()) {
                continue;
            }
            let Some(raw) = read_small(&project_root.join(&file)) else {
                continue;
            };
            let raw = without_ax_block(&raw);
            if raw.trim().is_empty() {
                continue;
            }
            if let Some(parsed) = parse_item(&file, &raw, source) {
                found.push((file, parsed));
            }
        }
    }
    let paths: Vec<String> = found.iter().map(|(p, _)| p.clone()).collect();
    let tracked = tracked(project_root, &paths);
    let history = provenance(project_root, &paths);
    let me = git(project_root, &["config", "user.email"])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    found
        .into_iter()
        .map(|(path, p)| {
            let info = history.get(&path);
            let shared = !repo || tracked.as_ref().is_some_and(|t| t.contains(&path));
            let by_colleague = shared
                && info.is_some_and(|i| me.as_deref() != Some(i.email.to_lowercase().as_str()));
            SharedItem {
                kind: p.kind.into(),
                hash: body_hash(&p.body),
                id: p.id,
                description: p.description,
                format: p.format.into(),
                format_label: format_label(p.format).into(),
                shared,
                maps: p.read_only.is_none(),
                read_only_reason: p.read_only,
                mapped: p.mapped,
                body: clip(&p.body),
                author: info.map(|i| i.author.clone()),
                author_email: info.map(|i| i.email.clone()),
                date: info.map(|i| i.date.clone()),
                commit: info.map(|i| i.commit.clone()),
                subject: info.map(|i| i.subject.clone()),
                by_colleague,
                first_seen: 0,
                changed_at: 0,
                path,
                route: origin.route.clone(),
                source_id: origin.source_id.clone(),
                source_name: origin.source_name.clone(),
                source_location: origin.source_location.clone(),
                synced_at: origin.synced_at,
                same_as_local: false,
            }
        })
        .collect()
}

/// Stamp first-seen and changed times from the state, and update the state.
fn stamp(items: &mut [SharedItem], state: &mut SharedState, now: i64) {
    let mut keep = BTreeMap::new();
    for item in items.iter_mut() {
        let key = match &item.source_id {
            Some(source) => format!(
                "{}:{}:{}:{}:{}",
                item.route, source, item.kind, item.id, item.path
            ),
            None => format!("{}:{}:{}", item.kind, item.id, item.path),
        };
        let entry = match state.seen.remove(&key) {
            Some(mut seen) => {
                if seen.hash != item.hash {
                    seen.hash = item.hash.clone();
                    seen.changed_at = now;
                }
                seen
            }
            None => SeenEntry {
                hash: item.hash.clone(),
                first_seen: now,
                changed_at: now,
            },
        };
        item.first_seen = entry.first_seen;
        item.changed_at = entry.changed_at;
        keep.insert(key, entry);
    }
    state.seen = keep;
}

/// Precedence: lower wins. Ax's own policy, the repository (committed, then
/// personal), a global location, a server.
fn rank(route: &str, shared: bool) -> u8 {
    match route {
        "local" => 0,
        "repo" if shared => 1,
        "repo" => 2,
        "global" => 3,
        _ => 4,
    }
}

fn side(item: &SharedItem) -> ConflictSide {
    let base = match (&item.source_name, item.route.as_str()) {
        (Some(name), "server") => format!("Shared by server {name}"),
        (Some(name), "global") => format!("{name} (global)"),
        _ => item.format_label.clone(),
    };
    ConflictSide {
        label: if item.shared {
            match &item.author {
                Some(a) => format!("{base} — {a}"),
                None => base,
            }
        } else {
            format!("{base} — personal, not committed")
        },
        route: item.route.clone(),
        in_effect: false,
        path: item
            .source_location
            .as_ref()
            .filter(|_| item.route == "global")
            .map(|root| format!("{}/{}", root.trim_end_matches('/'), item.path))
            .unwrap_or_else(|| item.path.clone()),
        format: item.format.clone(),
        author: item.author.clone(),
        date: item.date.clone(),
        commit: item.commit.clone(),
        body: item.body.clone(),
        hash: item.hash.clone(),
        truncated: item.body.chars().count() > BODY_MAX_CHARS,
    }
}

/// The policy in ax's database: kind → id → (body, source path).
pub type LocalPolicy = HashMap<(String, String), (String, String)>;

/// Read rules, skills and agents from ax's database.
pub async fn local_policy(pool: &SqlitePool) -> LocalPolicy {
    let mut out = HashMap::new();
    for (kind, sql) in [
        ("rule", "SELECT id, body, source_path FROM policy_rules"),
        ("skill", "SELECT name, body, source_path FROM policy_skills"),
        ("agent", "SELECT name, body, source_path FROM policy_agents"),
    ] {
        if let Ok(rows) = sqlx::query(sql).fetch_all(pool).await {
            for row in rows {
                let id: String = row.try_get(0).unwrap_or_default();
                let body: String = row.try_get(1).unwrap_or_default();
                let source: String = row.try_get(2).unwrap_or_default();
                out.insert((kind.to_string(), id), (body, source));
            }
        }
    }
    out
}

/// Same id with a different text: between files (of any route), or between a
/// file and ax's database. Identical copies are not a conflict. Each conflict
/// marks the side ax uses now by precedence; ax never picks for the user.
pub fn conflicts(items: &[SharedItem], local: &LocalPolicy) -> Vec<SharedConflict> {
    let mut groups: BTreeMap<(String, String), Vec<&SharedItem>> = BTreeMap::new();
    for item in items {
        groups
            .entry((item.kind.clone(), item.id.clone()))
            .or_default()
            .push(item);
    }
    let mut out = Vec::new();
    for ((kind, id), mut group) in groups {
        group.sort_by_key(|i| rank(&i.route, i.shared));
        let hashes: HashSet<&str> = group.iter().map(|i| i.hash.as_str()).collect();
        let db = local.get(&(kind.clone(), id.clone()));
        let db_hash = db.map(|(body, _)| body_hash(body));
        let db_side = |body: &str, source: &str| ConflictSide {
            label: "ax policy on this computer".into(),
            route: "local".into(),
            in_effect: true,
            path: source.to_string(),
            format: "ax".into(),
            author: None,
            date: None,
            commit: None,
            body: clip(body),
            hash: body_hash(body),
            truncated: body.chars().count() > BODY_MAX_CHARS,
        };
        if group.len() > 1 && hashes.len() > 1 {
            let names: Vec<String> = group
                .iter()
                .map(|i| match &i.source_name {
                    Some(name) => format!("{} ({name})", i.path),
                    None => format!("{} ({})", i.path, i.format_label),
                })
                .collect();
            let mut sides: Vec<ConflictSide> = group.iter().map(|i| side(i)).collect();
            match (db, db_hash.as_deref()) {
                (Some((body, source)), Some(h)) if !hashes.contains(h) => {
                    sides.insert(0, db_side(body, source));
                }
                (Some(_), Some(h)) => {
                    if let Some(pos) = group.iter().position(|i| i.hash == h) {
                        sides[pos].in_effect = true;
                    }
                }
                _ => sides[0].in_effect = true,
            }
            out.push(SharedConflict {
                kind: kind.clone(),
                id: id.clone(),
                reason: "same-id".into(),
                summary: format!(
                    "{} files define the {kind} `{id}` with a different text: {}",
                    group.len(),
                    names.join(", ")
                ),
                sides,
            });
            continue;
        }
        let (Some((body, source)), Some(h)) = (db, db_hash.as_deref()) else {
            continue;
        };
        if hashes.contains(h) {
            continue;
        }
        let item = group[0];
        // An ax file and its own database row are one item; they only differ
        // when the database was edited after the file, which is a conflict too.
        let sides = vec![side(item), db_side(body, source)];
        let who = item
            .author
            .as_deref()
            .filter(|_| item.by_colleague)
            .map(|a| format!("{a}'s "))
            .unwrap_or_default();
        let place = match (&item.source_name, item.route.as_str()) {
            (Some(name), "server") => format!("server {name}"),
            (Some(name), _) => name.clone(),
            _ => item.path.clone(),
        };
        out.push(SharedConflict {
            kind: kind.clone(),
            id: id.clone(),
            reason: "overrides-local".into(),
            summary: format!(
                "{who}{} `{id}` in {place} differs from the {kind} ax uses now",
                item.format_label
            ),
            sides,
        });
    }
    out
}

/// Mark the items whose text is the policy ax uses now.
pub fn mark_same_as_local(items: &mut [SharedItem], local: &LocalPolicy) {
    for item in items.iter_mut() {
        item.same_as_local = local
            .get(&(item.kind.clone(), item.id.clone()))
            .is_some_and(|(body, _)| body_hash(body) == item.hash);
    }
}

/// Agent files in `.claude/agents` that ax wrote from its own agents: ax's
/// copy, not something a colleague shared.
async fn drop_ax_exports(pool: &SqlitePool, project_root: &Path, items: &mut Vec<SharedItem>) {
    let Ok(rows) =
        sqlx::query("SELECT name, export_hash FROM policy_agents WHERE export_hash IS NOT NULL")
            .fetch_all(pool)
            .await
    else {
        return;
    };
    let owned: HashSet<String> = rows
        .iter()
        .filter_map(|row| {
            let name: String = row.try_get(0).ok()?;
            let hash: Option<String> = row.try_get(1).ok()?;
            (crate::agent_export::export_state(project_root, &name, hash.as_deref()).state
                == "written")
                .then(|| format!("{}/{name}.md", crate::agent_export::IDE_AGENTS_DIR))
        })
        .collect();
    items.retain(|item| !(item.kind == "agent" && owned.contains(&item.path)));
}

/// Every item, without ax's own copies.
pub async fn scan_project(pool: &SqlitePool, project_root: &Path) -> Vec<SharedItem> {
    let mut items = scan(project_root);
    drop_ax_exports(pool, project_root, &mut items).await;
    items
}

/// An item a shared ax server sent (AX Admin pulls and caches them): the raw
/// text of the file as ax would write it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalItem {
    pub kind: String,
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub path: Option<String>,
    pub source_id: String,
    pub source_name: String,
    #[serde(default)]
    pub source_location: Option<String>,
    #[serde(default)]
    pub synced_at: Option<i64>,
    #[serde(default)]
    pub author: Option<String>,
}

/// Where an item of `kind` lives in ax's policy folder, and how it is read.
fn ax_layout(kind: &str, id: &str) -> Option<(String, Source)> {
    match kind {
        "rule" => Some((format!("rules/{id}.md"), Source::AxRules)),
        "skill" => Some((format!("skills/{id}/SKILL.md"), Source::Skills("ax"))),
        "agent" => Some((format!("agents/{id}.md"), Source::Agents("ax"))),
        _ => None,
    }
}

/// A name that is safe as a file name: letters, digits, `-`, `_` and `.`, not
/// starting with a dot.
pub fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Items from shared servers, read the way ax reads its own files.
pub fn external_items(list: &[ExternalItem]) -> Vec<SharedItem> {
    let mut out = Vec::new();
    for ext in list.iter().take(MAX_ITEMS) {
        if !safe_id(&ext.id) || ext.text.len() as u64 > MAX_FILE_BYTES {
            continue;
        }
        let Some((rel, source)) = ax_layout(&ext.kind, &ext.id) else {
            continue;
        };
        let Some(p) = parse_item(&rel, &ext.text, source) else {
            continue;
        };
        out.push(SharedItem {
            kind: p.kind.into(),
            hash: body_hash(&p.body),
            id: p.id,
            description: p.description,
            format: p.format.into(),
            format_label: format_label(p.format).into(),
            path: ext.path.clone().unwrap_or(rel),
            shared: true,
            maps: p.read_only.is_none(),
            read_only_reason: p.read_only,
            mapped: p.mapped,
            body: clip(&p.body),
            by_colleague: ext.author.is_some(),
            author: ext.author.clone(),
            author_email: None,
            date: None,
            commit: None,
            subject: None,
            first_seen: 0,
            changed_at: 0,
            route: "server".into(),
            source_id: Some(ext.source_id.clone()),
            source_name: Some(ext.source_name.clone()),
            source_location: ext.source_location.clone(),
            synced_at: ext.synced_at,
            same_as_local: false,
        });
    }
    out
}

/// The catalogue as `ax_policy_index action=shared` returns it, for the
/// repository only.
pub async fn catalog(pool: &SqlitePool, project_root: &Path) -> Value {
    catalog_with(pool, project_root, &[], false).await
}

/// The catalogue of all three routes: the repository, the shared global
/// locations registered in `~/.ax` (a git location is pulled when it is due,
/// or now with `sync`), and the server items AX Admin passes in.
pub async fn catalog_with(
    pool: &SqlitePool,
    project_root: &Path,
    external: &[ExternalItem],
    sync: bool,
) -> Value {
    let mut items = scan_project(pool, project_root).await;
    let global = crate::shared_sources::scan_all(sync);
    items.extend(global.items);
    items.extend(external_items(external));
    let mut state = load_state(project_root);
    let now = now_ms();
    stamp(&mut items, &mut state, now);
    let current = head(project_root);
    if state.head.is_none() {
        state.head = current.clone();
    }
    state.version = 1;
    state.scanned_at = now;
    save_state(project_root, &state);
    let local = local_policy(pool).await;
    mark_same_as_local(&mut items, &local);
    // What a server holds that this project already uses (bundled skills, the
    // same rule) adds nothing.
    let before = items.len();
    items.retain(|i| !(i.route == "server" && i.same_as_local));
    let server_same = before - items.len();
    let (conflicts, ignored_conflicts) = resolve::split_ignored(conflicts(&items, &local), &state);
    let count = |kind: &str| items.iter().filter(|i| i.kind == kind).count();
    let route = |route: &str| items.iter().filter(|i| i.route == route).count();
    json!({
        "head": current,
        "headChangedAt": state.head_changed_at,
        "previousHead": state.previous_head,
        "scannedAt": now,
        "counts": {
            "rules": count("rule"),
            "skills": count("skill"),
            "agents": count("agent"),
            "shared": items.iter().filter(|i| i.shared).count(),
            "byColleagues": items.iter().filter(|i| i.by_colleague).count(),
            "conflicts": conflicts.len(),
            "ignoredConflicts": ignored_conflicts.len(),
            "repo": route("repo"),
            "global": route("global"),
            "server": route("server"),
            "serverSameAsLocal": server_same,
        },
        "sources": global.sources,
        "items": items,
        "conflicts": conflicts,
        "ignoredConflicts": ignored_conflicts,
    })
}

/// Where adopting an item of `kind` writes it in the project's team policy
/// folder (`.agents` unless configured otherwise).
pub fn adopt_path(project_root: &Path, kind: &str, id: &str) -> Option<PathBuf> {
    if !safe_id(id) {
        return None;
    }
    let base = project_root.join(crate::config::agents_dir_name(project_root));
    match kind {
        "rule" => Some(base.join("rules").join(format!("{id}.mdc"))),
        "skill" => Some(base.join("skills").join(id).join("SKILL.md")),
        "agent" => Some(base.join("agents").join(format!("{id}.md"))),
        _ => None,
    }
}

/// Copy a shared item into the project's team policy, then import it.
/// An existing file with another text is never replaced without `overwrite`:
/// the answer is then `state: "exists"` with the text that is there.
pub async fn adopt(
    pool: &SqlitePool,
    project_root: &Path,
    kind: &str,
    id: &str,
    text: &str,
    overwrite: bool,
) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Err("Nothing to adopt: the text is empty".into());
    }
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err("The text is too large to adopt".into());
    }
    let (rel_parse, source) = ax_layout(kind, id).ok_or("Unknown kind or id")?;
    let parsed = parse_item(&rel_parse, text, source).ok_or("The text is not a valid ax item")?;
    if parsed.id != id {
        return Err(format!("The text names `{}`, not `{id}`", parsed.id));
    }
    if let Some(reason) = parsed.read_only {
        return Err(format!("Ax cannot use it as it is: {reason}"));
    }
    let path = adopt_path(project_root, kind, id).ok_or("Unknown kind or id")?;
    let rel = path
        .strip_prefix(project_root)
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    if forbidden(&rel) {
        return Err("That folder is private or inactive policy".into());
    }
    if let Ok(meta) = std::fs::symlink_metadata(&path) {
        if meta.file_type().is_symlink() {
            return Err(format!("{rel} is a link; ax does not write through it"));
        }
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        if normalized(&current) == normalized(text) {
            return Ok(json!({"state": "same", "path": rel}));
        }
        if !overwrite {
            return Ok(json!({"state": "exists", "path": rel, "current": clip(&current)}));
        }
    }
    let dir = path.parent().ok_or("No folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".adopt.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    let imported = if kind == "agent" {
        crate::agents::index_agents(pool, project_root, true)
            .await
            .is_ok()
    } else {
        crate::index::import_policy_from_files(pool, project_root, crate::index::ImportMode::Merge)
            .await
            .is_ok()
    };
    Ok(json!({"state": "written", "path": rel, "imported": imported}))
}

fn yaml_line(key: &str, value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '/' | ','))
        && !value.starts_with(' ');
    if plain {
        format!("{key}: {value}\n")
    } else {
        format!(
            "{key}: {}\n",
            serde_json::to_string(value).unwrap_or_default()
        )
    }
}

/// The text of one policy row as a file: the file it came from when it is in
/// the project (and not private or inactive), else written from the row.
fn export_text(
    project_root: &Path,
    source: &str,
    fallback: impl FnOnce() -> String,
) -> Option<(String, Option<String>)> {
    let src = source.trim().replace('\\', "/");
    let rel = if Path::new(&src).is_absolute() {
        let root = project_root.canonicalize().ok()?;
        let p = Path::new(&src).canonicalize().ok();
        // Outside the project (global or personal policy of the server's user): skipped.
        let r = p.as_ref().and_then(|p| p.strip_prefix(&root).ok())?;
        Some(r.to_string_lossy().replace('\\', "/"))
    } else if src.is_empty() {
        None
    } else {
        Some(src.trim_start_matches("root:").to_string())
    };
    if let Some(rel) = &rel {
        if forbidden(rel) || rel.split('/').any(|p| p == "..") {
            return None;
        }
        if let Some(text) = read_small(&project_root.join(rel)) {
            return Some((text, Some(rel.clone())));
        }
    }
    Some((fallback(), rel))
}

/// The project's rules, skills and agents for colleagues who pull them from
/// this server (`ax_policy_index action=export`): their file text, never
/// private or inactive policy, never policy from outside the project.
pub async fn export(pool: &SqlitePool, project_root: &Path) -> Value {
    let mut items: Vec<Value> = Vec::new();
    if let Ok(rows) =
        sqlx::query("SELECT id, level, always_apply, globs, body, source_path FROM policy_rules")
            .fetch_all(pool)
            .await
    {
        for row in rows {
            let id: String = row.try_get(0).unwrap_or_default();
            let level: String = row.try_get(1).unwrap_or_default();
            let always: i64 = row.try_get(2).unwrap_or_default();
            let globs: String = row.try_get(3).unwrap_or_default();
            let body: String = row.try_get(4).unwrap_or_default();
            let source: String = row.try_get(5).unwrap_or_default();
            let Some((text, path)) = export_text(project_root, &source, || {
                format!(
                    "---\n{}{}alwaysApply: {}\nglobs: {}\n---\n\n{body}\n",
                    yaml_line("id", &id),
                    yaml_line("level", &level),
                    always != 0,
                    if globs.trim().is_empty() {
                        "[]".into()
                    } else {
                        globs.clone()
                    },
                )
            }) else {
                continue;
            };
            items.push(json!({"kind": "rule", "id": id, "text": text, "path": path}));
        }
    }
    if let Ok(rows) = sqlx::query("SELECT name, description, body, source_path FROM policy_skills")
        .fetch_all(pool)
        .await
    {
        for row in rows {
            let id: String = row.try_get(0).unwrap_or_default();
            let description: String = row.try_get(1).unwrap_or_default();
            let body: String = row.try_get(2).unwrap_or_default();
            let source: String = row.try_get(3).unwrap_or_default();
            let Some((text, path)) = export_text(project_root, &source, || {
                format!(
                    "---\n{}{}---\n\n{body}\n",
                    yaml_line("name", &id),
                    yaml_line("description", &description)
                )
            }) else {
                continue;
            };
            items.push(json!({"kind": "skill", "id": id, "text": text, "path": path}));
        }
    }
    if let Ok(rows) = sqlx::query(
        "SELECT name, description, model, tools, body, source_path FROM policy_agents WHERE enabled = 1",
    )
    .fetch_all(pool)
    .await
    {
        for row in rows {
            let id: String = row.try_get(0).unwrap_or_default();
            let description: String = row.try_get(1).unwrap_or_default();
            let model: Option<String> = row.try_get(2).unwrap_or_default();
            let tools: Option<String> = row.try_get(3).unwrap_or_default();
            let body: String = row.try_get(4).unwrap_or_default();
            let source: String = row.try_get(5).unwrap_or_default();
            let Some((text, path)) = export_text(project_root, &source, || {
                let mut head = yaml_line("name", &id);
                head.push_str(&yaml_line("description", &description));
                if let Some(m) = model.as_deref().filter(|m| !m.is_empty()) {
                    head.push_str(&yaml_line("model", m));
                }
                if let Some(t) = tools.as_deref().filter(|t| !t.is_empty()) {
                    head.push_str(&yaml_line("tools", t));
                }
                format!("---\n{head}---\n\n{body}\n")
            }) else {
                continue;
            };
            items.push(json!({"kind": "agent", "id": id, "text": text, "path": path}));
        }
    }
    items.truncate(MAX_ITEMS);
    json!({
        "project": project_root.file_name().map(|n| n.to_string_lossy().to_string()),
        "exportedAt": now_ms(),
        "items": items,
    })
}

/// What `after_sync` did.
#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadRefresh {
    pub head_changed: bool,
    pub imported: bool,
    pub items: usize,
    pub conflicts: usize,
}

/// Called after a sync. When git `HEAD` moved since the last look (a pull, a
/// merge, a checkout), policy files are imported again and the catalogue is
/// refreshed, so what colleagues committed shows up without a manual import.
pub async fn after_sync(pool: &SqlitePool, project_root: &Path) -> HeadRefresh {
    let Some(current) = head(project_root) else {
        return HeadRefresh::default();
    };
    let mut state = load_state(project_root);
    if state.head.as_deref() == Some(current.as_str()) {
        return HeadRefresh::default();
    }
    let first = state.head.is_none();
    let mut refresh = HeadRefresh {
        head_changed: !first,
        ..HeadRefresh::default()
    };
    if !first
        && crate::config::load_policy_config(project_root).storage
            == crate::config::PolicyStorage::Database
    {
        let rules = crate::index::import_policy_from_files(
            pool,
            project_root,
            crate::index::ImportMode::Merge,
        )
        .await;
        let agents = crate::agents::index_agents(pool, project_root, true).await;
        refresh.imported = rules.is_ok() && agents.is_ok();
    }
    let mut items = scan_project(pool, project_root).await;
    let now = now_ms();
    stamp(&mut items, &mut state, now);
    if !first {
        state.previous_head = state.head.take();
        state.head_changed_at = Some(now);
    }
    state.head = Some(current);
    state.version = 1;
    state.scanned_at = now;
    save_state(project_root, &state);
    refresh.items = items.len();
    refresh.conflicts = conflicts(&items, &local_policy(pool).await).len();
    refresh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn run(root: &Path, args: &[&str], author: (&str, &str)) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["-c", &format!("user.name={}", author.0)])
            .args(["-c", &format!("user.email={}", author.1)])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn stem_drops_client_suffixes() {
        assert_eq!(stem(".github/agents/reviewer.agent.md"), "reviewer");
        assert_eq!(stem(".github/instructions/rust.instructions.md"), "rust");
        assert_eq!(stem(".cursor/rules/style.mdc"), "style");
        assert_eq!(stem(".codex/agents/fast.toml"), "fast");
    }

    #[test]
    fn the_ax_block_is_not_team_policy() {
        let text =
            "Team intro.\n<!-- AX_START -->\n## ax\nCall preflight.\n<!-- AX_END -->\nMore.\n";
        assert_eq!(without_ax_block(text), "Team intro.\n\nMore.\n");
        assert!(without_ax_block("<!-- AX_START -->x<!-- AX_END -->\n")
            .trim()
            .is_empty());
    }

    /// F-028: Copilot repository skills in `.github/skills` are in the catalogue.
    #[test]
    fn copilot_skills_in_github_folder_are_listed() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            ".github/skills/agent-contract/SKILL.md",
            "---\nname: agent-contract\ndescription: The contract every agent follows\n---\nFollow it.\n",
        );
        let items = scan(dir.path());
        let skill = items
            .iter()
            .find(|i| i.path == ".github/skills/agent-contract/SKILL.md")
            .expect("the .github skill is listed");
        assert_eq!(skill.kind, "skill");
        assert_eq!(skill.id, "agent-contract");
        assert_eq!(skill.format, "copilot");
    }

    #[test]
    fn private_policy_is_never_opened() {
        assert!(forbidden(".ax/policy-private/rules/a.md"));
        assert!(forbidden(".agents/policy-inactive/x/SKILL.md"));
        assert!(!forbidden(".agents/rules/a.md"));
    }

    #[test]
    fn formats_map_or_say_why_not() {
        let copilot = parse_item(
            ".github/agents/reviewer.agent.md",
            "---\nname: reviewer\ndescription: Reviews\ntools: ['read']\nhandoffs:\n  - label: x\n---\nReview it.\n",
            Source::Agents("copilot"),
        )
        .unwrap();
        assert_eq!(copilot.kind, "agent");
        assert!(copilot.read_only.unwrap().contains("handoffs"));

        let claude = parse_item(
            ".claude/agents/tester.md",
            "---\nname: tester\ndescription: Tests\ntools: Read, Grep\nmodel: sonnet\n---\nTest it.\n",
            Source::Agents("claude"),
        )
        .unwrap();
        assert!(claude.read_only.is_none());
        assert_eq!(claude.mapped["tools"], json!(["Read", "Grep"]));

        let cursor = parse_item(
            ".cursor/rules/style.mdc",
            "---\ndescription: Style\nglobs: src/**/*.ts\nalwaysApply: false\n---\nUse tabs.\n",
            Source::CursorRules,
        )
        .unwrap();
        assert_eq!(cursor.id, "style");
        assert_eq!(cursor.mapped["globs"], json!(["src/**/*.ts"]));

        let codex = parse_item(
            ".codex/agents/fast.toml",
            "description = \"Fast\"\nmodel = \"o4\"\n",
            Source::Agents("codex"),
        )
        .unwrap();
        assert_eq!(codex.description, "Fast");
        assert!(codex.read_only.is_some());

        let agents_md = parse_item("AGENTS.md", "# Rules\nBe kind.\n", Source::AgentsMd).unwrap();
        assert!(agents_md.read_only.unwrap().contains("folder"));

        let skill = parse_item(
            ".claude/skills/deploy/SKILL.md",
            "---\nname: deploy\ndescription: Deploys\nallowed-tools: Bash\n---\nSteps.\n",
            Source::Skills("claude"),
        )
        .unwrap();
        assert!(skill.read_only.unwrap().contains("allowed-tools"));
    }

    #[test]
    fn colleague_commit_shows_author_and_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let me = ("Gary", "gary@example.com");
        let colleague = ("Ada Colleague", "ada@example.com");
        run(root, &["init", "-q", "-b", "main"], me);
        run(root, &["config", "user.email", me.1], me);
        write(
            root,
            ".cursor/rules/style.mdc",
            "---\ndescription: Mine\n---\nUse tabs.\n",
        );
        run(root, &["add", "-A"], me);
        run(root, &["commit", "-q", "-m", "mine"], me);

        write(
            root,
            ".github/agents/reviewer.agent.md",
            "---\nname: reviewer\ndescription: Reviews PRs\ntools: ['read']\n---\nReview.\n",
        );
        write(
            root,
            ".cursor/rules/testing.mdc",
            "---\ndescription: Tests\nglobs: '**/*.rs'\n---\nWrite tests.\n",
        );
        write(
            root,
            ".claude/skills/release/SKILL.md",
            "---\nname: release\ndescription: Ship a release\n---\nTag and push.\n",
        );
        // Same id as the Cursor rule, other text: a conflict.
        write(
            root,
            ".github/instructions/style.instructions.md",
            "---\napplyTo: '**/*.ts'\n---\nUse spaces.\n",
        );
        run(root, &["add", "-A"], colleague);
        run(
            root,
            &["commit", "-q", "-m", "share team policy"],
            colleague,
        );
        write(
            root,
            ".claude/agents/scratch.md",
            "---\nname: scratch\ndescription: Mine\n---\nx\n",
        );
        write(root, ".ax/policy-private/rules/secret.md", "secret");

        let items = scan(root);
        let by = |path: &str| items.iter().find(|i| i.path == path).unwrap();
        for path in [
            ".github/agents/reviewer.agent.md",
            ".cursor/rules/testing.mdc",
            ".claude/skills/release/SKILL.md",
        ] {
            let item = by(path);
            assert!(item.shared, "{path}");
            assert!(item.by_colleague, "{path}");
            assert_eq!(item.author.as_deref(), Some("Ada Colleague"));
            assert_eq!(item.subject.as_deref(), Some("share team policy"));
        }
        assert_eq!(by(".github/agents/reviewer.agent.md").format, "copilot");
        assert_eq!(by(".cursor/rules/testing.mdc").kind, "rule");
        assert_eq!(by(".claude/skills/release/SKILL.md").kind, "skill");
        let mine = by(".cursor/rules/style.mdc");
        assert!(mine.shared && !mine.by_colleague);
        let personal = by(".claude/agents/scratch.md");
        assert!(!personal.shared && personal.author.is_none());
        assert!(items.iter().all(|i| !i.path.contains("policy-private")));

        let mut local = LocalPolicy::new();
        local.insert(
            ("skill".into(), "release".into()),
            ("Only tag.".into(), ".agents/skills/release/SKILL.md".into()),
        );
        let found = conflicts(&items, &local);
        let same = found.iter().find(|c| c.id == "style").unwrap();
        assert_eq!(same.reason, "same-id");
        assert_eq!(same.sides.len(), 2);
        let over = found.iter().find(|c| c.id == "release").unwrap();
        assert_eq!(over.reason, "overrides-local");
        assert!(over.summary.starts_with("Ada Colleague's"));
    }

    #[test]
    fn stamp_marks_new_and_changed() {
        let mut state = SharedState::default();
        let item = |hash: &str| SharedItem {
            kind: "rule".into(),
            id: "a".into(),
            description: String::new(),
            format: "cursor".into(),
            format_label: "Cursor".into(),
            path: ".cursor/rules/a.mdc".into(),
            shared: true,
            maps: true,
            read_only_reason: None,
            mapped: json!({}),
            body: String::new(),
            hash: hash.into(),
            author: None,
            author_email: None,
            date: None,
            commit: None,
            subject: None,
            by_colleague: false,
            first_seen: 0,
            changed_at: 0,
            route: "repo".into(),
            source_id: None,
            source_name: None,
            source_location: None,
            synced_at: None,
            same_as_local: false,
        };
        let mut items = vec![item("h1")];
        stamp(&mut items, &mut state, 10);
        assert_eq!((items[0].first_seen, items[0].changed_at), (10, 10));
        let mut items = vec![item("h1")];
        stamp(&mut items, &mut state, 20);
        assert_eq!((items[0].first_seen, items[0].changed_at), (10, 10));
        let mut items = vec![item("h2")];
        stamp(&mut items, &mut state, 30);
        assert_eq!((items[0].first_seen, items[0].changed_at), (10, 30));
    }

    fn routed(route: &str, id: &str, body: &str, shared: bool) -> SharedItem {
        SharedItem {
            kind: "rule".into(),
            id: id.into(),
            description: String::new(),
            format: "ax".into(),
            format_label: "ax".into(),
            path: format!("rules/{id}.md"),
            shared,
            maps: true,
            read_only_reason: None,
            mapped: json!({}),
            body: body.into(),
            hash: body_hash(body),
            author: None,
            author_email: None,
            date: None,
            commit: None,
            subject: None,
            by_colleague: false,
            first_seen: 0,
            changed_at: 0,
            route: route.into(),
            source_id: (route != "repo").then(|| "team".into()),
            source_name: (route != "repo").then(|| "Team".into()),
            source_location: None,
            synced_at: None,
            same_as_local: false,
        }
    }

    #[test]
    fn precedence_marks_the_side_in_effect_across_routes() {
        let items = vec![
            routed("server", "tabs", "Use tabs.", true),
            routed("global", "tabs", "Use spaces.", true),
            routed("repo", "tabs", "Use two spaces.", false),
        ];
        let found = conflicts(&items, &LocalPolicy::new());
        assert_eq!(found.len(), 1);
        let c = &found[0];
        assert_eq!(c.reason, "same-id");
        // The personal repository file wins over global and server.
        let winners: Vec<&str> = c
            .sides
            .iter()
            .filter(|s| s.in_effect)
            .map(|s| s.route.as_str())
            .collect();
        assert_eq!(winners, vec!["repo"]);
        assert_eq!(c.sides[0].route, "repo");
        assert!(c.sides.iter().any(|s| s.label == "Shared by server Team"));

        // ax's own policy wins over everything; it is added as a side.
        let mut local = LocalPolicy::new();
        local.insert(
            ("rule".into(), "tabs".into()),
            ("Use tabs, always.".into(), ".agents/rules/tabs.mdc".into()),
        );
        let found = conflicts(&items, &local);
        let c = &found[0];
        assert_eq!(c.sides[0].route, "local");
        assert_eq!(c.sides.iter().filter(|s| s.in_effect).count(), 1);
        assert!(c.sides[0].in_effect);

        // A global copy that matches ax's own policy is no conflict: it is in use.
        let mut items = vec![routed("global", "same", "Same text.", true)];
        let mut local = LocalPolicy::new();
        local.insert(
            ("rule".into(), "same".into()),
            ("Same text.".into(), "x".into()),
        );
        assert!(conflicts(&items, &local).is_empty());
        mark_same_as_local(&mut items, &local);
        assert!(items[0].same_as_local);
    }

    #[test]
    fn server_items_are_read_like_ax_files_and_unsafe_ids_dropped() {
        let ext = |id: &str, kind: &str, text: &str| ExternalItem {
            kind: kind.into(),
            id: id.into(),
            text: text.into(),
            path: None,
            source_id: "srv".into(),
            source_name: "team-ax".into(),
            source_location: Some("https://ax.example.com".into()),
            synced_at: Some(5),
            author: None,
        };
        let items = external_items(&[
            ext(
                "review",
                "agent",
                "---\nname: review\ndescription: Reviews\n---\nReview it.\n",
            ),
            ext("../evil", "rule", "---\nid: x\n---\nx\n"),
            ext(
                "deploy",
                "skill",
                "---\nname: deploy\ndescription: Ship\n---\nShip it.\n",
            ),
            ext("odd", "macro", "x"),
        ]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].route, "server");
        assert_eq!(items[0].kind, "agent");
        assert_eq!(items[0].source_name.as_deref(), Some("team-ax"));
        assert_eq!(items[0].synced_at, Some(5));
        assert_eq!(items[1].id, "deploy");
        assert!(safe_id("code-review_2.x"));
        assert!(!safe_id(".hidden"));
        assert!(!safe_id("a/b"));
    }

    #[tokio::test]
    async fn adopt_writes_into_team_policy_and_never_replaces_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        crate::config::write_project_policy_storage(
            dir.path(),
            crate::config::PolicyStorage::Files,
        )
        .unwrap();
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .unwrap();
        let pool = db.pool().clone();
        let text = "---\nname: reviewer\ndescription: Reviews changes\n---\nReview the diff.\n";
        let done = adopt(&pool, dir.path(), "agent", "reviewer", text, false)
            .await
            .unwrap();
        assert_eq!(done["state"], "written");
        let path = adopt_path(dir.path(), "agent", "reviewer").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        let again = adopt(&pool, dir.path(), "agent", "reviewer", text, false)
            .await
            .unwrap();
        assert_eq!(again["state"], "same");
        let other = "---\nname: reviewer\ndescription: Reviews\n---\nAnother text.\n";
        let asked = adopt(&pool, dir.path(), "agent", "reviewer", other, false)
            .await
            .unwrap();
        assert_eq!(asked["state"], "exists");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            text,
            "not replaced without asking"
        );
        let replaced = adopt(&pool, dir.path(), "agent", "reviewer", other, true)
            .await
            .unwrap();
        assert_eq!(replaced["state"], "written");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), other);
        assert!(
            adopt(&pool, dir.path(), "agent", "other", text, false)
                .await
                .is_err(),
            "the text names another id"
        );
        assert!(adopt(&pool, dir.path(), "rule", "../x", "x", false)
            .await
            .is_err());
    }
}

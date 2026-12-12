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
}

/// One side of a conflict.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictSide {
    pub label: String,
    pub path: String,
    pub format: String,
    pub author: Option<String>,
    pub date: Option<String>,
    pub commit: Option<String>,
    pub body: String,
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

/// Every item in the clients' folders, with git provenance. Does not touch
/// the catalogue state.
pub fn scan(project_root: &Path) -> Vec<SharedItem> {
    let mut found: Vec<(String, Parsed)> = Vec::new();
    for (rel, source) in sources(project_root) {
        let depth = match source {
            Source::Skills(_) => SKILL_DEPTH,
            _ => 2,
        };
        for file in files_under(project_root, &rel, depth) {
            if found.len() >= MAX_ITEMS {
                break;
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
            let shared = tracked.as_ref().is_some_and(|t| t.contains(&path));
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
            }
        })
        .collect()
}

/// Stamp first-seen and changed times from the state, and update the state.
fn stamp(items: &mut [SharedItem], state: &mut SharedState, now: i64) {
    let mut keep = BTreeMap::new();
    for item in items.iter_mut() {
        let key = format!("{}:{}:{}", item.kind, item.id, item.path);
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

fn side(item: &SharedItem) -> ConflictSide {
    ConflictSide {
        label: if item.shared {
            match &item.author {
                Some(a) => format!("{} — {}", item.format_label, a),
                None => item.format_label.clone(),
            }
        } else {
            format!("{} — personal, not committed", item.format_label)
        },
        path: item.path.clone(),
        format: item.format.clone(),
        author: item.author.clone(),
        date: item.date.clone(),
        commit: item.commit.clone(),
        body: item.body.clone(),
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

/// Same id with a different text: between files, or between a file and ax's
/// database. Identical copies are not a conflict.
pub fn conflicts(items: &[SharedItem], local: &LocalPolicy) -> Vec<SharedConflict> {
    let mut groups: BTreeMap<(String, String), Vec<&SharedItem>> = BTreeMap::new();
    for item in items {
        groups
            .entry((item.kind.clone(), item.id.clone()))
            .or_default()
            .push(item);
    }
    let mut out = Vec::new();
    for ((kind, id), group) in groups {
        let hashes: HashSet<&str> = group.iter().map(|i| i.hash.as_str()).collect();
        if group.len() > 1 && hashes.len() > 1 {
            let names: Vec<String> = group
                .iter()
                .map(|i| format!("{} ({})", i.path, i.format_label))
                .collect();
            out.push(SharedConflict {
                kind: kind.clone(),
                id: id.clone(),
                reason: "same-id".into(),
                summary: format!(
                    "{} files define the {kind} `{id}` with a different text: {}",
                    group.len(),
                    names.join(", ")
                ),
                sides: group.iter().map(|i| side(i)).collect(),
            });
            continue;
        }
        let Some((body, source)) = local.get(&(kind.clone(), id.clone())) else {
            continue;
        };
        if hashes.contains(body_hash(body).as_str()) {
            continue;
        }
        let item = group[0];
        // An ax file and its own database row are one item; they only differ
        // when the database was edited after the file, which is a conflict too.
        let mut sides = vec![side(item)];
        sides.push(ConflictSide {
            label: "ax policy on this computer".into(),
            path: source.clone(),
            format: "ax".into(),
            author: None,
            date: None,
            commit: None,
            body: clip(body),
        });
        let who = item
            .author
            .as_deref()
            .filter(|_| item.by_colleague)
            .map(|a| format!("{a}'s "))
            .unwrap_or_default();
        out.push(SharedConflict {
            kind: kind.clone(),
            id: id.clone(),
            reason: "overrides-local".into(),
            summary: format!(
                "{who}{} `{id}` in {} differs from the {kind} ax uses now",
                item.format_label, item.path
            ),
            sides,
        });
    }
    out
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

/// The catalogue as `ax_policy_index action=shared` returns it.
pub async fn catalog(pool: &SqlitePool, project_root: &Path) -> Value {
    let mut items = scan_project(pool, project_root).await;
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
    let conflicts = conflicts(&items, &local);
    let count = |kind: &str| items.iter().filter(|i| i.kind == kind).count();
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
        },
        "items": items,
        "conflicts": conflicts,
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
}

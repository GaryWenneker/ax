//! Agent definitions: the third kind of policy, next to rules and skills.
//!
//! An agent is `<agents dir>/agents/<name>.md`: frontmatter in the format
//! Claude Code uses (`name`, `description`, `tools`, `model`, `maxTurns`), the
//! fields every policy item has (`enabled`, `status`, `scope`), and a body.
//! Frontmatter keys Ax does not know are kept as they are. Project scope only.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use sqlx::{Row, SqlitePool};

use crate::agent_export::{
    export_state, is_symlink, read_for_import, sync_export, unmanaged_agents, AgentExport,
    UnmanagedAgent,
};
use crate::config::{load_policy_config, PolicyStorage};
use crate::parse::{format_validation, split_frontmatter, yaml_scalar, yaml_string};
use crate::types::{PolicyItemStatus, PolicyProperties, PolicySkip};

pub const AGENT_NAME_MAX_CHARS: usize = 64;
pub const AGENT_NAME_RULE: &str = "name must be 1 to 64 characters: a-z, 0-9 and -";

const KNOWN_KEYS: &[&str] = &[
    "name",
    "description",
    "model",
    "tools",
    "maxTurns",
    "enabled",
    "status",
    "scope",
];

/// Frontmatter keys only Ax orchestration reads (agent-orchestration-overhaul
/// SPEC-04 R9). They stay in the policy file and are never written to the
/// IDE copy: no vendor reads them, and permissions, budgets and parents are
/// Ax's own business. Metadata (`displayName`, `tags`, `owner`, `extra`,
/// `importedFrom`) is not on the list: an unknown key reaches the IDE copy as
/// it always did. `memory` is Ax's only as a map (a selector); as text it is
/// Claude Code's own key and is exported.
pub const ORCHESTRATION_ONLY_KEYS: &[&str] = &[
    "kind",
    "parent",
    "overrides",
    "vendor",
    "fallbacks",
    "budget",
    "permissions",
    "executionPolicy",
    "rules",
    "specs",
    "plans",
    "memory",
    "vendorOverrides",
    "listMode",
    "grants",
    "context",
];

/// Whether `key: value` stays out of the IDE copy.
fn orchestration_only(key: &str, value: &Value) -> bool {
    ORCHESTRATION_ONLY_KEYS.contains(&key) && !(key == "memory" && value.is_string())
}

/// True when `name` can name an agent and its files.
pub fn is_valid_agent_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= AGENT_NAME_MAX_CHARS
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentFrontmatter {
    pub name: String,
    pub description: String,
    pub model: Option<String>,
    /// As written: one text (`Read, Grep`) or a list of names.
    pub tools: Option<Value>,
    pub max_turns: Option<u32>,
    pub enabled: bool,
    pub status: String,
    pub scope: String,
    /// Keys Ax does not know, kept as they are.
    pub properties: PolicyProperties,
}

impl AgentFrontmatter {
    /// Read and validate frontmatter given as a JSON object. The error names
    /// the field that is wrong.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let map = value
            .as_object()
            .ok_or_else(|| "frontmatter must be an object".to_string())?;
        let present = |key: &str| map.get(key).filter(|v| !v.is_null());

        let name = match present("name") {
            Some(Value::String(s)) if is_valid_agent_name(s) => s.clone(),
            _ => return Err(AGENT_NAME_RULE.into()),
        };
        let description = match present("description") {
            Some(Value::String(s)) if !s.trim().is_empty() => s.clone(),
            Some(Value::String(_)) | None => return Err("description is required".into()),
            Some(_) => return Err("description must be text".into()),
        };
        let model = match present("model") {
            None => None,
            Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
            Some(_) => return Err("model must be text".into()),
        };
        let tools = match present("tools") {
            None => None,
            Some(Value::String(s)) if s.trim().is_empty() => None,
            Some(v @ Value::String(_)) => Some(v.clone()),
            Some(Value::Array(items)) if items.is_empty() => None,
            Some(v @ Value::Array(items)) if items.iter().all(Value::is_string) => Some(v.clone()),
            Some(_) => return Err("tools must be text or a list of names".into()),
        };
        let max_turns = match present("maxTurns") {
            None => None,
            Some(v) => Some(
                v.as_u64()
                    .filter(|n| *n >= 1)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| "maxTurns must be a positive whole number".to_string())?,
            ),
        };
        let enabled = match present("enabled") {
            None => true,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err("enabled must be true or false".into()),
        };
        let status = match present("status") {
            None => PolicyItemStatus::Approved,
            Some(Value::String(s)) => PolicyItemStatus::parse(s)
                .ok_or_else(|| "status must be approved, pending, or rejected".to_string())?,
            Some(_) => return Err("status must be approved, pending, or rejected".into()),
        }
        .as_str()
        .to_string();
        match present("scope") {
            None => {}
            Some(Value::String(s)) if s == "project" => {}
            Some(_) => return Err("scope must be project".into()),
        }

        let mut properties = PolicyProperties::new();
        // Keys Ax does not know are kept as they are, an empty value included.
        for (key, val) in map {
            if KNOWN_KEYS.contains(&key.as_str()) {
                continue;
            }
            properties.insert(key.clone(), val.clone());
        }

        Ok(Self {
            name,
            description,
            model,
            tools,
            max_turns,
            enabled,
            status,
            scope: "project".into(),
            properties,
        })
    }

    /// The frontmatter as one flat JSON object, unknown keys included.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("name".into(), json!(self.name));
        map.insert("description".into(), json!(self.description));
        if let Some(tools) = &self.tools {
            map.insert("tools".into(), tools.clone());
        }
        if let Some(model) = &self.model {
            map.insert("model".into(), json!(model));
        }
        if let Some(turns) = self.max_turns {
            map.insert("maxTurns".into(), json!(turns));
        }
        for (key, val) in &self.properties {
            map.insert(key.clone(), val.clone());
        }
        map.insert("enabled".into(), json!(self.enabled));
        map.insert("status".into(), json!(self.status));
        map.insert("scope".into(), json!(self.scope));
        Value::Object(map)
    }
}

/// One agent as stored: its frontmatter, body, file text and where it lives.
#[derive(Debug, Clone, PartialEq)]
pub struct PolicyAgent {
    pub frontmatter: AgentFrontmatter,
    pub body: String,
    pub raw: String,
    pub source_path: String,
    /// Hash of the IDE file Ax wrote for this agent, when it wrote one.
    pub export_hash: Option<String>,
}

impl PolicyAgent {
    /// The item as `ax_policy_manage` returns it, without server file paths.
    pub fn item_json(&self) -> Value {
        json!({ "frontmatter": self.frontmatter.to_json(), "body": self.body, "raw": self.raw })
    }
}

/// The text of an agent file. `policy_fields` adds `enabled`, `status` and
/// `scope`; the IDE copy leaves them out.
pub fn serialize_agent(fm: &AgentFrontmatter, body: &str, policy_fields: bool) -> String {
    let mut lines = vec![
        "---".to_string(),
        format!("name: {}", yaml_scalar(&fm.name)),
        format!("description: {}", yaml_string(&fm.description)),
    ];
    match &fm.tools {
        Some(Value::String(s)) => lines.push(format!("tools: {}", yaml_scalar(s))),
        Some(list) => lines.push(format!("tools: {list}")),
        None => {}
    }
    if let Some(model) = &fm.model {
        lines.push(format!("model: {}", yaml_scalar(model)));
    }
    if let Some(turns) = fm.max_turns {
        lines.push(format!("maxTurns: {turns}"));
    }
    // The IDE copy leaves out what only Ax orchestration reads.
    let properties: PolicyProperties = fm
        .properties
        .iter()
        .filter(|(key, value)| policy_fields || !orchestration_only(key, value))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if !properties.is_empty() {
        if let Ok(yaml) = serde_yaml::to_string(&properties) {
            // Blank lines stay: they may be part of a multi-line value.
            lines.extend(
                yaml.trim_end()
                    .lines()
                    .filter(|line| *line != "---")
                    .map(str::to_string),
            );
        }
    }
    if policy_fields {
        lines.push(format!("enabled: {}", fm.enabled));
        lines.push(format!("status: {}", yaml_scalar(&fm.status)));
        lines.push(format!("scope: {}", yaml_scalar(&fm.scope)));
    }
    lines.push("---".into());
    lines.push(String::new());
    lines.push(body.trim().to_string());
    lines.push(String::new());
    lines.join("\n")
}

/// Parse the text of an agent file into frontmatter and body.
pub fn parse_agent(raw: &str) -> Result<(AgentFrontmatter, String), String> {
    let (yaml, body) = split_frontmatter(raw).map_err(|e| format_validation(&e))?;
    let value: serde_yaml::Value =
        serde_yaml::from_str(&yaml).map_err(|e| format!("frontmatter: {e}"))?;
    if !value.is_mapping() {
        return Err("frontmatter must be a list of keys".into());
    }
    let json = serde_json::to_value(&value).map_err(|e| format!("frontmatter: {e}"))?;
    Ok((AgentFrontmatter::from_json(&json)?, body))
}

/// The folder that holds the agent files of this project.
pub fn agents_folder(project_root: &Path) -> PathBuf {
    crate::agents_share::agents_dir(project_root).join("agents")
}

fn agent_file(project_root: &Path, name: &str) -> PathBuf {
    agents_folder(project_root).join(format!("{name}.md"))
}

fn db_err(e: sqlx::Error) -> String {
    e.to_string()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

const AGENT_SELECT: &str = "SELECT name, description, model, tools, max_turns, body, source_path, \
     enabled, status, scope, properties, export_hash FROM policy_agents";

fn agent_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<PolicyAgent, String> {
    let tools: Option<String> = row.try_get("tools").map_err(db_err)?;
    let properties: String = row.try_get("properties").map_err(db_err)?;
    let max_turns: Option<i64> = row.try_get("max_turns").map_err(db_err)?;
    let enabled: i64 = row.try_get("enabled").map_err(db_err)?;
    let frontmatter = AgentFrontmatter {
        name: row.try_get("name").map_err(db_err)?,
        description: row.try_get("description").map_err(db_err)?,
        model: row.try_get("model").map_err(db_err)?,
        tools: tools.and_then(|t| serde_json::from_str(&t).ok()),
        max_turns: max_turns.and_then(|n| u32::try_from(n).ok()),
        enabled: enabled != 0,
        status: row.try_get("status").map_err(db_err)?,
        scope: row.try_get("scope").map_err(db_err)?,
        properties: serde_json::from_str(&properties).unwrap_or_default(),
    };
    let body: String = row.try_get("body").map_err(db_err)?;
    Ok(PolicyAgent {
        raw: serialize_agent(&frontmatter, &body, true),
        frontmatter,
        body,
        source_path: row.try_get("source_path").map_err(db_err)?,
        export_hash: row.try_get("export_hash").map_err(db_err)?,
    })
}

async fn select_all(pool: &SqlitePool) -> Result<Vec<PolicyAgent>, String> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{AGENT_SELECT} ORDER BY name COLLATE NOCASE ASC"
    )))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(agent_from_row).collect()
}

async fn select_one(pool: &SqlitePool, name: &str) -> Result<Option<PolicyAgent>, String> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{AGENT_SELECT} WHERE name = ?"
    )))
    .bind(name)
    .fetch_optional(pool)
    .await
    .map_err(db_err)?;
    row.as_ref().map(agent_from_row).transpose()
}

/// Insert or replace the row. The recorded IDE file hash is left as it is.
async fn upsert(
    pool: &SqlitePool,
    fm: &AgentFrontmatter,
    body: &str,
    raw: &str,
    source_path: &str,
) -> Result<i64, String> {
    sqlx::query_scalar(
        "INSERT INTO policy_agents (name, description, model, tools, max_turns, body, source_path, content_hash, updated_at, enabled, status, scope, properties, version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                 (SELECT COALESCE(MAX(version), 0) + 1 FROM policy_revisions
                  WHERE kind = 'agent' AND item_id = ?1))
         ON CONFLICT(name) DO UPDATE SET
           description=excluded.description, model=excluded.model, tools=excluded.tools,
           max_turns=excluded.max_turns, body=excluded.body, source_path=excluded.source_path,
           version=CASE WHEN policy_agents.content_hash = excluded.content_hash
                        THEN policy_agents.version
                        ELSE MAX(policy_agents.version, excluded.version - 1) + 1 END,
           content_hash=excluded.content_hash, updated_at=excluded.updated_at,
           enabled=excluded.enabled, status=excluded.status, scope=excluded.scope,
           properties=excluded.properties
         RETURNING version",
    )
    .bind(&fm.name)
    .bind(&fm.description)
    .bind(&fm.model)
    .bind(fm.tools.as_ref().map(Value::to_string))
    .bind(fm.max_turns.map(i64::from))
    .bind(body)
    .bind(source_path)
    .bind(crate::revisions::content_hash(raw))
    .bind(now_ms())
    .bind(fm.enabled as i32)
    .bind(&fm.status)
    .bind(&fm.scope)
    .bind(serde_json::to_string(&fm.properties).unwrap_or_else(|_| "{}".into()))
    .fetch_one(pool)
    .await
    .map_err(db_err)
}

async fn record_export(pool: &SqlitePool, name: &str, hash: Option<&str>) -> Result<(), String> {
    sqlx::query("UPDATE policy_agents SET export_path = ?, export_hash = ? WHERE name = ?")
        .bind(hash.map(|_| crate::agent_export::ide_rel_path(name)))
        .bind(hash)
        .bind(name)
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

async fn delete_row(pool: &SqlitePool, name: &str) -> Result<bool, String> {
    let done = sqlx::query("DELETE FROM policy_agents WHERE name = ?")
        .bind(name)
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(done.rows_affected() > 0)
}

/// Record where the policy file of an agent is and the hash it has now, as
/// Ax wrote or read it. An empty `source_path` means the row has no file yet.
async fn record_file(
    pool: &SqlitePool,
    name: &str,
    source_path: &str,
    file_hash: Option<&str>,
) -> Result<(), String> {
    sqlx::query("UPDATE policy_agents SET source_path = ?, file_hash = ? WHERE name = ?")
        .bind(source_path)
        .bind(file_hash)
        .bind(name)
        .execute(pool)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// The hash of each row's policy file as Ax last saw it, and its source path.
async fn file_states(
    pool: &SqlitePool,
) -> Result<std::collections::HashMap<String, (Option<String>, String)>, String> {
    // A row indexed from a file before migration 49 has no file hash, but a
    // source path; its content hash is then the hash of the file Ax read. A
    // row made in database mode has neither and owns no file.
    let rows = sqlx::query(
        "SELECT name, CASE WHEN file_hash IS NULL AND source_path != '' THEN content_hash ELSE file_hash END, source_path FROM policy_agents",
    )
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    rows.iter()
        .map(|row| {
            Ok((
                row.try_get::<String, _>(0).map_err(db_err)?,
                (
                    row.try_get::<Option<String>, _>(1).map_err(db_err)?,
                    row.try_get::<String, _>(2).map_err(db_err)?,
                ),
            ))
        })
        .collect()
}

/// The hash of the file at `path`, or `None` when there is no file there.
fn hash_on_disk(path: &Path) -> Option<String> {
    std::fs::symlink_metadata(path).ok()?;
    Some(
        std::fs::read(path)
            .map(|bytes| crate::agent_export::bytes_hash(&bytes))
            .unwrap_or_else(|_| "unreadable".into()),
    )
}

/// What an index pass over the agent files did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentIndexResult {
    pub agents_indexed: u32,
    /// Files that could not be used, by path, with the reason.
    pub skipped: Vec<PolicySkip>,
}

/// Bring the rows in step with the agent files. In files mode the files are
/// the truth: a row without a usable file is removed. In database mode the
/// rows are the truth and files are only read with `force` (and merged).
pub async fn index_agents(
    pool: &SqlitePool,
    project_root: &Path,
    force: bool,
) -> Result<AgentIndexResult, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    index_agents_locked(pool, project_root, force).await
}

async fn index_agents_locked(
    pool: &SqlitePool,
    project_root: &Path,
    force: bool,
) -> Result<AgentIndexResult, String> {
    let storage = load_policy_config(project_root).storage;
    let mut result = AgentIndexResult::default();
    let folder = agents_folder(project_root);
    let reads_files = storage == PolicyStorage::Files || force;
    let folder_link = is_symlink(&folder);
    if folder_link && reads_files {
        result.skipped.push(PolicySkip {
            path: shown_path(project_root, &folder),
            reason: "a symbolic link; Ax does not follow it, and keeps every agent as it is".into(),
            kept: true,
        });
    }
    let states = file_states(pool).await?;
    let known = |name: &str| states.get(name).and_then(|(hash, _)| hash.clone());
    // Agents whose file this pass leaves alone; their rows stay as they are.
    let mut held: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Agents whose file this pass just wrote out; they are not read back.
    let mut written: std::collections::HashSet<String> = std::collections::HashSet::new();
    let skip = |result: &mut AgentIndexResult, path: &Path, reason: String, kept: bool| {
        result.skipped.push(PolicySkip {
            path: shown_path(project_root, path),
            reason,
            kept,
        });
    };

    if storage == PolicyStorage::Files && !folder_link {
        // Rows saved in database mode have no file yet. After a switch to
        // files they are written out, however the storage was switched. A
        // file that changed since Ax last wrote or read it is somebody's work:
        // it is not written over, and the row is kept as it is.
        for agent in select_all(pool).await? {
            if !agent.source_path.is_empty() {
                continue;
            }
            let name = agent.frontmatter.name.clone();
            let path = agent_file(project_root, &name);
            if is_symlink(&path) {
                skip(
                    &mut result,
                    &path,
                    "a symbolic link; Ax does not follow it".into(),
                    true,
                );
                held.insert(name);
                continue;
            }
            let on_disk = hash_on_disk(&path);
            if on_disk.is_some() && on_disk != known(&name) {
                skip(
                    &mut result,
                    &path,
                    "changed in the database and in this file since Ax last wrote it; delete the file to keep the database text, or delete the agent to keep the file".into(),
                    true,
                );
                held.insert(name);
                continue;
            }
            let outcome = std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&path, agent.raw.as_bytes()));
            match outcome {
                Ok(()) => {
                    let hash = crate::agent_export::bytes_hash(agent.raw.as_bytes());
                    record_file(pool, &name, &path.to_string_lossy(), Some(&hash)).await?;
                    written.insert(name);
                }
                Err(e) => {
                    skip(
                        &mut result,
                        &path,
                        format!("could not be written: {e}"),
                        true,
                    );
                    held.insert(name);
                }
            }
        }
    }

    let mut seen: std::collections::HashSet<String> = written.clone();
    // Set when the folder cannot be listed: nothing is then known to be gone.
    let mut unlisted = false;
    if reads_files && !folder_link {
        let mut files: Vec<PathBuf> = match std::fs::read_dir(&folder) {
            Ok(entries) => entries.flatten().map(|e| e.path()).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                skip(
                    &mut result,
                    &folder,
                    format!("cannot be listed ({e}); Ax keeps every agent as it is"),
                    true,
                );
                unlisted = true;
                Vec::new()
            }
        };
        files.sort();
        for path in files {
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            if held.contains(&stem) || written.contains(&stem) {
                continue;
            }
            let row = states.contains_key(&stem);
            if is_symlink(&path) {
                skip(
                    &mut result,
                    &path,
                    "a symbolic link; Ax does not follow it".into(),
                    row,
                );
                if row {
                    seen.insert(stem);
                }
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let raw = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) => {
                    skip(&mut result, &path, e.to_string(), row);
                    if row {
                        seen.insert(stem);
                    }
                    continue;
                }
            };
            let hash = crate::agent_export::bytes_hash(&raw);
            // Unchanged since Ax last wrote or read it: the row is the truth
            // (in database mode it may hold a newer text than the file).
            if known(&stem).as_deref() == Some(hash.as_str()) {
                seen.insert(stem);
                continue;
            }
            // A row saved in database mode is ahead of its file. If the file
            // changed too, neither is taken over the other (this is a forced
            // index in database mode; files mode held it above already).
            if states
                .get(&stem)
                .is_some_and(|(_, source)| source.is_empty())
            {
                skip(
                    &mut result,
                    &path,
                    "changed in the database and in this file since Ax last wrote it; delete the file to keep the database text, or delete the agent to keep the file".into(),
                    true,
                );
                held.insert(stem);
                continue;
            }
            let parsed = String::from_utf8(raw)
                .map_err(|_| "not UTF-8 text".to_string())
                .and_then(|text| parse_agent(&text).map(|(fm, body)| (fm, body, text)))
                .and_then(|(fm, body, text)| {
                    if fm.name == stem {
                        Ok((fm, body, text))
                    } else {
                        Err(format!("name '{}' does not match the file name", fm.name))
                    }
                });
            match parsed {
                Ok((fm, body, text)) => {
                    let version = upsert(pool, &fm, &body, &text, &path.to_string_lossy()).await?;
                    // A file changed outside Ax is a new version too, and its
                    // history keeps it (SPEC-04 R6).
                    crate::revisions::record_agent_revision(
                        pool, &fm.name, &text, version, "index",
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    record_file(pool, &fm.name, &path.to_string_lossy(), Some(&hash)).await?;
                    // The IDE copy follows the file (C2, C3): a change that
                    // came by a pull reaches Claude Code too.
                    if let Some(mut agent) = select_one(pool, &fm.name).await? {
                        sync_and_record(pool, project_root, &mut agent).await?;
                    }
                    seen.insert(fm.name);
                }
                Err(reason) => {
                    // A file that cannot be read keeps the row indexed from it
                    // earlier, with the hash of its IDE file: fixing the file
                    // picks it up again, and nothing is written over it.
                    skip(&mut result, &path, reason, row);
                    if row {
                        seen.insert(stem);
                    }
                }
            }
        }
    }

    if storage == PolicyStorage::Files && !folder_link && !unlisted {
        for agent in select_all(pool).await? {
            let name = &agent.frontmatter.name;
            if seen.contains(name) || held.contains(name) || agent.source_path.is_empty() {
                continue;
            }
            // The file was removed outside Ax: the agent goes, and so does the
            // IDE copy Ax wrote for it. A file Ax does not own stays.
            let _ = sync_export(project_root, name, None, agent.export_hash.as_deref());
            delete_row(pool, name).await?;
        }
    }
    heal_revisions(pool).await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM policy_agents")
        .fetch_one(pool)
        .await
        .map_err(db_err)?;
    result.agents_indexed = count as u32;
    Ok(result)
}

/// Give every agent's current version its revision (SPEC-04 R6). A row
/// indexed before revisions held versions, or whose text no revision holds,
/// gets one now; when its version number is already taken by other text, the
/// row moves to the next free number first. A row whose file no longer has
/// the indexed text is left for the next index pass.
async fn heal_revisions(pool: &SqlitePool) -> Result<(), String> {
    let missing: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT a.name, a.content_hash, a.version FROM policy_agents a
         WHERE NOT EXISTS (
             SELECT 1 FROM policy_revisions r
             WHERE r.kind = 'agent' AND r.item_id = a.name
               AND r.version = a.version AND r.content_hash = a.content_hash)",
    )
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    for (name, hash, version) in missing {
        let Some(agent) = select_one(pool, &name).await? else {
            continue;
        };
        // The text the row was indexed from: the file when it still holds
        // it, else the row written out (database mode).
        let from_file = (!agent.source_path.is_empty())
            .then(|| std::fs::read(&agent.source_path).ok())
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok());
        let raw = from_file
            .into_iter()
            .chain(std::iter::once(serialize_agent(
                &agent.frontmatter,
                &agent.body,
                true,
            )))
            .find(|raw| crate::revisions::content_hash(raw) == hash);
        let Some(raw) = raw else {
            continue;
        };
        let taken: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM policy_revisions WHERE kind = 'agent' AND item_id = ? AND version = ?",
        )
        .bind(&name)
        .bind(version)
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
        let version = if taken.is_some() {
            let next: i64 = sqlx::query_scalar(
                "UPDATE policy_agents SET version = (
                     SELECT COALESCE(MAX(version), 0) + 1 FROM policy_revisions
                     WHERE kind = 'agent' AND item_id = ?1)
                 WHERE name = ?1 RETURNING version",
            )
            .bind(&name)
            .fetch_one(pool)
            .await
            .map_err(db_err)?;
            next
        } else {
            version
        };
        crate::revisions::record_agent_revision(pool, &name, &raw, version, "index")
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The path of `path` inside the project, for messages.
fn shown_path(project_root: &Path, path: &Path) -> String {
    path.strip_prefix(project_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every agent of the project by name, the files in the IDE folder that
/// belong to no agent, and the policy files Ax could not use.
pub async fn list_agents(pool: &SqlitePool, project_root: &Path) -> Result<AgentList, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock_for_read(project_root).await?;
    let index = index_agents_locked(pool, project_root, false).await?;
    let agents = select_all(pool).await?;
    let names: Vec<String> = agents.iter().map(|a| a.frontmatter.name.clone()).collect();
    // Personal agents (T-015) are read from their files in the home folder.
    let (private, private_problems) = match crate::paths::home_dir() {
        Some(home) => crate::private_agents::list_private_agents(&home),
        None => (Vec::new(), Vec::new()),
    };
    let known: Vec<PolicyAgent> = agents
        .iter()
        .cloned()
        .chain(private.iter().map(|p| p.agent.clone()))
        .collect();
    let mut problems = index.skipped;
    problems.extend(private_problems);
    Ok(AgentList {
        unmanaged: unmanaged_agents(project_root, &names),
        found: crate::agent_discovery::found_agents(project_root, &known),
        agents,
        private,
        problems,
    })
}

/// The answer of [`list_agents`].
#[derive(Debug, Clone)]
pub struct AgentList {
    pub agents: Vec<PolicyAgent>,
    pub unmanaged: Vec<UnmanagedAgent>,
    /// Agent files on this computer that policy does not hold: the Claude
    /// Code folders of the project and the user, and other clients' folders.
    pub found: Vec<crate::agent_discovery::FoundAgent>,
    /// The user's personal agents (`~/.ax/private_policy/agents`, scope
    /// `private_user`). One may have the name of a project agent: it then
    /// shadows that agent for this user.
    pub private: Vec<crate::private_agents::PrivateAgent>,
    /// Policy files Ax could not use, with the path inside the project.
    pub problems: Vec<PolicySkip>,
}

pub async fn get_agent(
    pool: &SqlitePool,
    project_root: &Path,
    name: &str,
) -> Result<Option<PolicyAgent>, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock_for_read(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    select_one(pool, name).await
}

/// One agent with its stored version, both read under the writer's lock, so
/// the version is the one of the text returned (the `basedOn` of an edit,
/// review 08-2). `None` when the agent does not exist.
pub async fn get_agent_versioned(
    pool: &SqlitePool,
    project_root: &Path,
    name: &str,
) -> Result<Option<(PolicyAgent, Option<i64>)>, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock_for_read(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    let Some(agent) = select_one(pool, name).await? else {
        return Ok(None);
    };
    let version = agent_version(pool, name).await?;
    Ok(Some((agent, version)))
}

/// The state of an agent's IDE copy, without changing anything.
pub fn agent_export_state(project_root: &Path, agent: &PolicyAgent) -> AgentExport {
    export_state(
        project_root,
        &agent.frontmatter.name,
        agent.export_hash.as_deref(),
    )
}

/// A saved agent, the state of its IDE copy, and whether it is new.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedAgent {
    pub agent: PolicyAgent,
    pub export: AgentExport,
    pub created: bool,
    /// The version this save wrote, read under the writer's lock, so it is
    /// the version of `agent` and never of a later save (review 08-2).
    pub version: Option<i64>,
}

/// Write the agent's IDE copy (or remove it when disabled) and record it. The
/// agent is already saved: a file that cannot be changed is reported in the
/// answer, not as a failed save.
/// Whether the agent has an IDE copy: it is enabled and it is an agent, not
/// a project's override of a global agent (`overrides: global`), which is a
/// patch and never exported (SPEC-04 R4).
fn exported(agent: &PolicyAgent) -> bool {
    agent.frontmatter.enabled
        && agent.frontmatter.properties.get("overrides") != Some(&Value::String("global".into()))
}

async fn sync_and_record(
    pool: &SqlitePool,
    project_root: &Path,
    agent: &mut PolicyAgent,
) -> Result<AgentExport, String> {
    let name = agent.frontmatter.name.clone();
    let content = exported(agent).then(|| serialize_agent(&agent.frontmatter, &agent.body, false));
    let outcome = match sync_export(
        project_root,
        &name,
        content.as_deref(),
        agent.export_hash.as_deref(),
    ) {
        Ok(outcome) => outcome,
        Err(error) => return Ok(AgentExport::failed(&name, &error)),
    };
    if let Some(record) = outcome.record {
        record_export(pool, &name, record.as_deref()).await?;
        agent.export_hash = record;
    }
    Ok(outcome.export)
}

/// What `ax agent sync` did to the IDE copy of one agent.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportItem {
    pub agent: String,
    /// The IDE file, relative to the project root.
    pub path: String,
    /// `create`, `update`, `unchanged`, `remove` or `conflict`.
    pub status: &'static str,
    pub written: bool,
    /// Lines only in the file on disk (`-`) and only in the new copy (`+`).
    pub diff: Vec<String>,
    /// Why a conflict was not written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

fn line_diff(old: &str, new: &str) -> Vec<String> {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let mut diff: Vec<String> = old_lines
        .iter()
        .filter(|line| !new_lines.contains(line))
        .map(|line| format!("-{line}"))
        .collect();
    diff.extend(
        new_lines
            .iter()
            .filter(|line| !old_lines.contains(line))
            .map(|line| format!("+{line}")),
    );
    diff
}

/// Bring the IDE copies in step with the agents, as policy does after every
/// save, and report each one: the one writer of `.claude/agents` (SPEC-04
/// R9). `names` empty means every agent. A file Ax does not own is a
/// conflict; `force` overwrites such a regular file and never a link.
/// `dry_run` writes nothing.
pub async fn export_agents(
    pool: &SqlitePool,
    project_root: &Path,
    names: &[String],
    force: bool,
    dry_run: bool,
) -> Result<Vec<ExportItem>, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    let agents = select_all(pool).await?;
    for name in names {
        if !agents.iter().any(|agent| &agent.frontmatter.name == name) {
            return Err(format!("agent not found: {name}"));
        }
    }
    let mut items = Vec::new();
    for agent in agents
        .iter()
        .filter(|agent| names.is_empty() || names.contains(&agent.frontmatter.name))
    {
        let name = agent.frontmatter.name.as_str();
        let path = crate::agent_export::ide_rel_path(name);
        let file = project_root.join(&path);
        let content =
            exported(agent).then(|| serialize_agent(&agent.frontmatter, &agent.body, false));
        let on_disk = if is_symlink(&file) {
            None
        } else {
            std::fs::read_to_string(&file).ok()
        };
        let state = export_state(project_root, name, agent.export_hash.as_deref());
        let linked = state.state == "conflict"
            && crate::agent_export::reached_through_link(project_root, name);
        let (status, reason) = match (state.state, &content, &on_disk) {
            ("conflict", _, _) => ("conflict", state.reason.clone()),
            (_, Some(new), Some(old)) if old == new => ("unchanged", None),
            (_, Some(_), Some(_)) => ("update", None),
            (_, Some(_), None) => ("create", None),
            (_, None, Some(_)) => ("remove", None),
            (_, None, None) => ("unchanged", None),
        };
        if state.reason.as_deref() == Some(crate::agent_export::NO_IDE_FOLDER_REASON) {
            items.push(ExportItem {
                agent: name.to_string(),
                path,
                status: "unchanged",
                written: false,
                diff: Vec::new(),
                reason: state.reason.clone(),
            });
            continue;
        }
        let diff = line_diff(
            on_disk.as_deref().unwrap_or(""),
            content.as_deref().unwrap_or(""),
        );
        let mut written = false;
        if !dry_run && status != "unchanged" {
            let mut agent = agent.clone();
            if status == "conflict" {
                if force && !linked && content.is_some() {
                    // The explicit authorization: take the file over.
                    agent.export_hash = on_disk
                        .as_deref()
                        .map(|text| crate::agent_export::bytes_hash(text.as_bytes()));
                    record_export(pool, name, agent.export_hash.as_deref()).await?;
                    let export = sync_and_record(pool, project_root, &mut agent).await?;
                    written = export.state == "written";
                }
            } else {
                let export = sync_and_record(pool, project_root, &mut agent).await?;
                written = export.state != "conflict";
            }
        }
        items.push(ExportItem {
            agent: name.to_string(),
            path,
            status,
            written,
            diff,
            reason,
        });
    }
    Ok(items)
}

/// Take over the IDE copy of `name` when `owned_by_ax` accepts its bytes: a
/// file another Ax writer wrote and nobody changed since (SPEC-04 R10). A
/// link, a missing file or bytes it does not accept are left alone.
pub async fn adopt_export(
    pool: &SqlitePool,
    project_root: &Path,
    name: &str,
    owned_by_ax: impl Fn(&[u8]) -> bool,
) -> Result<bool, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    if select_one(pool, name).await?.is_none() {
        return Ok(false);
    }
    let file = project_root.join(crate::agent_export::ide_rel_path(name));
    if crate::agent_export::reached_through_link(project_root, name) || !file.is_file() {
        return Ok(false);
    }
    let Ok(bytes) = std::fs::read(&file) else {
        return Ok(false);
    };
    if !owned_by_ax(&bytes) {
        return Ok(false);
    }
    record_export(pool, name, Some(&crate::agent_export::bytes_hash(&bytes))).await?;
    Ok(true)
}

/// Write the policy file (files mode) and the row, and record a revision.
/// The IDE copy is not touched. Returns the agent and whether it is new.
async fn store_locked(
    pool: &SqlitePool,
    project_root: &Path,
    frontmatter: AgentFrontmatter,
    body: &str,
    based_on: Option<i64>,
) -> Result<(PolicyAgent, bool), String> {
    let name = frontmatter.name.clone();
    if !is_valid_agent_name(&name) {
        return Err(AGENT_NAME_RULE.into());
    }
    let existing = select_one(pool, &name).await?;
    if let Some(based_on) = based_on {
        let current: Option<i64> =
            sqlx::query_scalar("SELECT version FROM policy_agents WHERE name = ?")
                .bind(&name)
                .fetch_optional(pool)
                .await
                .map_err(db_err)?;
        let current = current.unwrap_or(0);
        if current != based_on {
            return Err(version_conflict(current, based_on));
        }
    }
    let raw = serialize_agent(&frontmatter, body, true);
    let path = agent_file(project_root, &name);
    let files = load_policy_config(project_root).storage == PolicyStorage::Files;
    if files {
        let folder = agents_folder(project_root);
        let shown = shown_path(project_root, &path);
        if is_symlink(&folder) || is_symlink(&path) {
            return Err(format!(
                "{shown} is reached through a symbolic link; Ax does not write through it"
            ));
        }
        // The file must be the one Ax last indexed. Anything else (a file
        // that cannot be read as an agent, or one changed since) is someone's
        // work and is not written over.
        let on_disk = hash_on_disk(&path);
        if on_disk.is_some() {
            let indexed = file_states(pool)
                .await?
                .remove(&name)
                .and_then(|(hash, _)| hash);
            if indexed.is_none() || on_disk != indexed {
                return Err(format!(
                    "{shown} is there but cannot be read as this agent (it was written or changed outside Ax); fix or remove it first"
                ));
            }
        }
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        std::fs::write(&path, raw.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let body = body.trim().to_string();
    let file_hash = files.then(|| crate::agent_export::bytes_hash(raw.as_bytes()));
    // In database mode the file stays as it was, so the hash Ax owns it by is
    // the one from before this save (none for a new agent).
    let kept = if files {
        None
    } else {
        file_states(pool)
            .await?
            .remove(&name)
            .and_then(|(hash, _)| hash)
    };
    // In database mode no file is written: an empty source path says so, and
    // a later switch to files writes the row out.
    let source = if files {
        path.to_string_lossy().to_string()
    } else {
        String::new()
    };
    let version = upsert(pool, &frontmatter, &body, &raw, &source).await?;
    if files {
        record_file(pool, &name, &source, file_hash.as_deref()).await?;
    } else {
        // The file stays as it was; only the source path says it is behind.
        record_file(pool, &name, "", kept.as_deref()).await?;
    }
    crate::revisions::record_agent_revision(
        pool,
        &name,
        &raw,
        version,
        crate::revisions::SOURCE_SAVE,
    )
    .await
    .map_err(|e| e.to_string())?;
    let agent = PolicyAgent {
        frontmatter,
        body,
        raw,
        source_path: source,
        export_hash: existing.as_ref().and_then(|e| e.export_hash.clone()),
    };
    Ok((agent, existing.is_none()))
}

async fn save_locked(
    pool: &SqlitePool,
    project_root: &Path,
    frontmatter: AgentFrontmatter,
    body: &str,
    based_on: Option<i64>,
) -> Result<SavedAgent, String> {
    let (mut agent, created) =
        store_locked(pool, project_root, frontmatter, body, based_on).await?;
    let export = sync_and_record(pool, project_root, &mut agent).await?;
    let version = agent_version(pool, &agent.frontmatter.name).await?;
    Ok(SavedAgent {
        agent,
        export,
        created,
        version,
    })
}

/// Create or replace an agent, then bring its IDE copy in step.
pub async fn save_agent(
    pool: &SqlitePool,
    project_root: &Path,
    frontmatter: AgentFrontmatter,
    body: &str,
) -> Result<SavedAgent, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    save_locked(pool, project_root, frontmatter, body, None).await
}

/// Like [`save_agent`], but refused with a version conflict unless the
/// agent is still at version `based_on` (0: it must not exist yet). The check
/// and the write happen under one lock that other processes honour too.
pub async fn save_agent_based_on(
    pool: &SqlitePool,
    project_root: &Path,
    frontmatter: AgentFrontmatter,
    body: &str,
    based_on: i64,
) -> Result<SavedAgent, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    save_locked(pool, project_root, frontmatter, body, Some(based_on)).await
}

/// One earlier revision of an agent that is moved into policy.
#[derive(Debug, Clone)]
pub struct ImportedRevision {
    pub version: i64,
    /// The whole policy file text of that revision.
    pub raw: String,
    pub created_at: i64,
}

/// Create a new agent together with its earlier revisions and its current
/// version number, under the same locks as every agent writer: a second
/// writer (another migration, a save) waits, and a second creation of the
/// same name is a version conflict. Used by `ax agent migrate`.
pub async fn import_agent_with_history(
    pool: &SqlitePool,
    project_root: &Path,
    frontmatter: AgentFrontmatter,
    body: &str,
    history: &[ImportedRevision],
    version: i64,
) -> Result<SavedAgent, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    let name = frontmatter.name.clone();
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT version FROM policy_agents WHERE name = ?")
            .bind(&name)
            .fetch_optional(pool)
            .await
            .map_err(db_err)?;
    if let Some(current) = exists {
        return Err(version_conflict(current, 0));
    }
    // An earlier agent with this name left revisions (they are never
    // removed): its numbers are taken, so the import would give one number
    // two texts. That is a conflict, not a renumbering.
    if earlier_revisions(pool, &name).await? > 0 {
        return Err(format!(
            "agent {name} has revisions from an earlier agent with this name; Ax does not \
             mix the two histories"
        ));
    }
    // What this import may write, noted before it writes: undo removes a
    // file only when it was not there before and holds exactly this text.
    let before = ImportWrites {
        policy: (!present(&agent_file(project_root, &name))).then(|| {
            crate::agent_export::bytes_hash(serialize_agent(&frontmatter, body, true).as_bytes())
        }),
        ide: (!present(&project_root.join(crate::agent_export::ide_rel_path(&name)))).then(|| {
            crate::agent_export::bytes_hash(
                serialize_agent(&frontmatter, body.trim(), false).as_bytes(),
            )
        }),
    };
    // The agent first, then its history and its own number in one
    // transaction. A failure at any step takes back what this import wrote,
    // so a second run imports the agent whole.
    let saved = match save_locked(pool, project_root, frontmatter, body, Some(0)).await {
        Ok(saved) => Ok(saved),
        Err(error) => Err(format!("agent {name} could not be saved ({error})")),
    };
    let outcome = match saved {
        Ok(saved) => match import_history_tx(pool, &name, history, version).await {
            Ok(()) => Ok(saved),
            Err(error) => Err(format!(
                "agent {name}: its history could not be imported ({error})"
            )),
        },
        Err(error) => Err(error),
    };
    match outcome {
        Ok(mut saved) => {
            saved.created = true;
            Ok(saved)
        }
        Err(error) => match undo_import(pool, project_root, &name, &before).await {
            Ok(()) => Err(format!("{error}; nothing was kept")),
            Err(undo) => Err(format!(
                "{error}; what was written could not be taken back ({undo}). Remove agent {name} \
                 before the next run"
            )),
        },
    }
}

/// The files an import may create: the hash of the text it would write, or
/// None when a file was already there (it is then not this import's).
struct ImportWrites {
    policy: Option<String>,
    ide: Option<String>,
}

fn present(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// The history and the version of an imported agent, in one transaction.
async fn import_history_tx(
    pool: &SqlitePool,
    name: &str,
    history: &[ImportedRevision],
    version: i64,
) -> Result<(), String> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(db_err)?;
    // Only the revision the save just wrote: the newest of this name.
    sqlx::query(
        "UPDATE policy_revisions SET version = ?1
         WHERE id = (SELECT MAX(id) FROM policy_revisions WHERE kind = 'agent' AND item_id = ?2)",
    )
    .bind(version)
    .bind(name)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    sqlx::query("UPDATE policy_agents SET version = ?1 WHERE name = ?2")
        .bind(version)
        .bind(name)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    for old in history.iter().filter(|old| old.version < version) {
        sqlx::query(
            "INSERT INTO policy_revisions (kind, item_id, content_hash, body, source, created_at, version)
             VALUES ('agent', ?, ?, ?, 'import', ?, ?)",
        )
        .bind(name)
        .bind(crate::revisions::content_hash(&old.raw))
        .bind(&old.raw)
        .bind(old.created_at)
        .bind(old.version)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

/// Take back an agent whose import failed: its row, its revisions, its
/// policy file and its IDE copy, as far as this import wrote them. A file is
/// removed only when Ax owns it, or when it was not there before the import
/// and holds exactly the text the import writes; a link is never followed.
async fn undo_import(
    pool: &SqlitePool,
    project_root: &Path,
    name: &str,
    before: &ImportWrites,
) -> Result<(), String> {
    let mut problems = Vec::new();
    let existing = select_one(pool, name).await;
    let owned = file_states(pool)
        .await
        .map(|mut states| states.remove(name).and_then(|(hash, _)| hash));
    // The IDE copy.
    let ide = project_root.join(crate::agent_export::ide_rel_path(name));
    match &existing {
        Ok(Some(agent)) if agent.export_hash.is_some() => {
            if let Err(e) = sync_export(project_root, name, None, agent.export_hash.as_deref()) {
                problems.push(e);
            }
        }
        _ => {
            if before.ide.is_some() && !is_symlink(&ide) && hash_on_disk(&ide) == before.ide {
                if let Err(e) = std::fs::remove_file(&ide) {
                    problems.push(format!("{}: {e}", ide.display()));
                }
            }
        }
    }
    if let Err(e) = &existing {
        problems.push(e.clone());
    }
    // The policy file.
    let path = agent_file(project_root, name);
    let ours = match &owned {
        Ok(Some(hash)) => Some(hash.clone()),
        _ => before.policy.clone(),
    };
    if let Err(e) = &owned {
        problems.push(e.clone());
    }
    if ours.is_some() && !is_symlink(&path) && hash_on_disk(&path) == ours {
        if let Err(e) = std::fs::remove_file(&path) {
            problems.push(format!("{}: {e}", path.display()));
        }
    }
    // The row and its revisions, together.
    let rows = async {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(db_err)?;
        sqlx::query("DELETE FROM policy_agents WHERE name = ?")
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        sqlx::query("DELETE FROM policy_revisions WHERE kind = 'agent' AND item_id = ?")
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)
    };
    if let Err(e) = rows.await {
        problems.push(e);
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// The number of revisions kept for agent `name`.
pub async fn earlier_revisions(pool: &SqlitePool, name: &str) -> Result<i64, String> {
    sqlx::query_scalar("SELECT COUNT(*) FROM policy_revisions WHERE kind = 'agent' AND item_id = ?")
        .bind(name)
        .fetch_one(pool)
        .await
        .map_err(db_err)
}

#[cfg(test)]
async fn saved_version(pool: &SqlitePool, name: &str) -> Result<i64, String> {
    sqlx::query_scalar("SELECT version FROM policy_agents WHERE name = ?")
        .bind(name)
        .fetch_one(pool)
        .await
        .map_err(db_err)
}

/// The stored version of a project agent; `None` when it does not exist.
pub async fn agent_version(pool: &SqlitePool, name: &str) -> Result<Option<i64>, String> {
    sqlx::query_scalar("SELECT version FROM policy_agents WHERE name = ?")
        .bind(name)
        .fetch_optional(pool)
        .await
        .map_err(db_err)
}

const CONFLICT_PREFIX: &str = "version conflict: the agent is at version ";

fn version_conflict(current: i64, based_on: i64) -> String {
    format!("{CONFLICT_PREFIX}{current}, the save was based on version {based_on}")
}

/// The current and the based-on version of a conflict error from
/// [`save_agent_based_on`].
pub fn parse_version_conflict(error: &str) -> Option<(i64, i64)> {
    let rest = error.strip_prefix(CONFLICT_PREFIX)?;
    let (current, rest) = rest.split_once(", the save was based on version ")?;
    Some((current.parse().ok()?, rest.trim().parse().ok()?))
}

/// Switch an agent on or off. `None` when no agent has that name.
pub async fn set_agent_enabled(
    pool: &SqlitePool,
    project_root: &Path,
    name: &str,
    enabled: bool,
) -> Result<Option<SavedAgent>, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    let Some(existing) = select_one(pool, name).await? else {
        return Ok(None);
    };
    let mut frontmatter = existing.frontmatter;
    frontmatter.enabled = enabled;
    save_locked(pool, project_root, frontmatter, &existing.body, None)
        .await
        .map(Some)
}

/// What a delete did with the agent's files.
#[derive(Debug, Clone, PartialEq)]
pub struct DeletedAgent {
    /// The IDE copy afterwards.
    pub export: AgentExport,
    /// Why the policy file was left in place, when it was.
    pub policy_file_left: Option<String>,
}

/// Delete an agent and the files Ax owns. `None` when no agent has that name.
pub async fn delete_agent(
    pool: &SqlitePool,
    project_root: &Path,
    name: &str,
) -> Result<Option<DeletedAgent>, String> {
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    let Some(existing) = select_one(pool, name).await? else {
        return Ok(None);
    };
    let export = match sync_export(project_root, name, None, existing.export_hash.as_deref()) {
        Ok(outcome) => outcome.export,
        Err(error) => AgentExport::failed(name, &error),
    };
    // The policy file goes when it is still what Ax last wrote or read, in
    // either storage mode (otherwise a switch back to files would bring the
    // agent back). A file somebody changed, or a link, stays, and the answer
    // says so: in files mode the next index reads that file again.
    let path = agent_file(project_root, name);
    let shown = shown_path(project_root, &path);
    let owned = file_states(pool)
        .await?
        .remove(name)
        .and_then(|(hash, _)| hash);
    let policy_file_left = if is_symlink(&agents_folder(project_root)) || is_symlink(&path) {
        Some(format!(
            "{shown} is reached through a symbolic link and was left in place"
        ))
    } else if !path.is_file() {
        None
    } else if hash_on_disk(&path) == owned {
        // The agent goes either way; a file that cannot be removed is named.
        std::fs::remove_file(&path)
            .err()
            .map(|e| format!("{shown} could not be removed ({e}); remove it too, or the agent comes back from it"))
    } else {
        Some(format!(
            "{shown} was changed outside Ax and was left in place; remove it too, or the agent comes back from it"
        ))
    };
    delete_row(pool, name).await?;
    // The removal is in the project's policy history, as for rules and skills.
    // The agent is gone either way, so a history that cannot be written does
    // not turn the delete into an error.
    if let Err(e) = crate::history::note_removed(
        &crate::history::project_history_path(project_root),
        "agent",
        &format!("agents/{name}.md"),
    ) {
        eprintln!("[ax policy] agent {name} deleted; the history was not written: {e}");
    }
    Ok(Some(DeletedAgent {
        export,
        policy_file_left,
    }))
}

/// Make an agent from a file in the IDE folder that no agent is named after.
/// The file itself is not changed; Ax owns it from now on.
pub async fn import_agent(
    pool: &SqlitePool,
    project_root: &Path,
    name: &str,
) -> Result<SavedAgent, String> {
    if !is_valid_agent_name(name) {
        return Err(AGENT_NAME_RULE.into());
    }
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    if select_one(pool, name).await?.is_some() {
        return Err(format!("agent already in policy: {name}"));
    }
    let bytes = read_for_import(project_root, name)?;
    let text = String::from_utf8(bytes.clone()).map_err(|_| {
        format!(
            "{} is not UTF-8 text",
            crate::agent_export::ide_rel_path(name)
        )
    })?;
    let (frontmatter, body) = parse_agent(&text)?;
    if frontmatter.name != name {
        return Err(format!(
            "the file names its agent '{}', not '{name}'",
            frontmatter.name
        ));
    }
    // The IDE file stays as it is. Ax records its hash and owns it from now on.
    let (mut agent, _) = store_locked(pool, project_root, frontmatter, &body, None).await?;
    let owned = crate::agent_export::bytes_hash(&bytes);
    record_export(pool, name, Some(&owned)).await?;
    agent.export_hash = Some(owned);
    // A disabled agent does not belong in the IDE folder (C3): the file Ax
    // now owns is removed. An enabled one is left exactly as it was.
    let export = if exported(&agent) {
        agent_export_state(project_root, &agent)
    } else {
        sync_and_record(pool, project_root, &mut agent).await?
    };
    let version = agent_version(pool, name).await?;
    Ok(SavedAgent {
        agent,
        export,
        created: true,
        version,
    })
}

/// Make (or, with `replace`, overwrite) an agent from a file the listing
/// found. A file in another folder is copied and stays where it is. A file in
/// the project's `.claude/agents` moves to `.claude/agents/<name>.md`, the
/// one place Ax writes an agent, so Claude Code does not see it twice.
pub async fn import_found_agent(
    pool: &SqlitePool,
    project_root: &Path,
    read: crate::agent_discovery::FoundRead,
    replace: bool,
) -> Result<SavedAgent, String> {
    let name = read.frontmatter.name.clone();
    let _writer = crate::write_lock::policy_write_lock(project_root).await;
    let _agents = crate::write_lock::agent_file_lock(project_root).await?;
    index_agents_locked(pool, project_root, false).await?;
    if !replace && select_one(pool, &name).await?.is_some() {
        return Err(format!("agent already in policy: {name}"));
    }
    let in_ide_folder = read.found.source == crate::agent_discovery::SOURCE_PROJECT;
    let canonical = project_root.join(crate::agent_export::ide_rel_path(&name));
    let (mut agent, created) =
        store_locked(pool, project_root, read.frontmatter, &read.body, None).await?;
    if in_ide_folder && read.file == canonical {
        // The file that was read is the agent's own IDE copy: Ax owns it now
        // and writes it the way it writes every agent.
        let owned = crate::agent_export::bytes_hash(&read.bytes);
        record_export(pool, &name, Some(&owned)).await?;
        agent.export_hash = Some(owned);
    }
    let export = sync_and_record(pool, project_root, &mut agent).await?;
    if in_ide_folder
        && read.file != canonical
        && export.state == "written"
        && std::fs::read(&read.file).is_ok_and(|now| now == read.bytes)
    {
        // Policy and the new IDE copy hold the text; a failure leaves a
        // second copy behind, which the next listing shows again.
        let _ = std::fs::remove_file(&read.file);
    }
    let version = agent_version(pool, &name).await?;
    Ok(SavedAgent {
        agent,
        export,
        created,
        version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    async fn project(storage: PolicyStorage) -> (TempDir, SqlitePool) {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        crate::config::write_project_policy_storage(dir.path(), storage).unwrap();
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .unwrap();
        (dir, db.pool().clone())
    }

    fn frontmatter(value: Value) -> AgentFrontmatter {
        AgentFrontmatter::from_json(&value).unwrap()
    }

    fn validator() -> AgentFrontmatter {
        frontmatter(json!({
            "name": "spec-validator",
            "description": "Validates implementation against specifications.",
            "tools": "Read, Grep, Glob",
            "model": "sonnet",
            "maxTurns": 30,
        }))
    }

    fn ide_path(root: &Path, name: &str) -> PathBuf {
        root.join(".claude")
            .join("agents")
            .join(format!("{name}.md"))
    }

    /// SPEC-04 R6: runs name an agent version, so agent history is never
    /// pruned; rules and skills keep their cap.
    #[tokio::test]
    async fn r6_agent_history_is_not_capped() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let saves = crate::revisions::POLICY_REVISION_CAP + 5;
        for n in 0..saves {
            save_agent(&pool, dir.path(), validator(), &format!("Body {n}."))
                .await
                .unwrap();
        }
        let kept: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM policy_revisions WHERE kind = 'agent' AND item_id = 'spec-validator'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(kept, saves);
        for n in 0..saves {
            crate::revisions::record_if_changed(&pool, "rule", "r", &format!("{n}"), "save")
                .await
                .unwrap();
        }
        let rules: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM policy_revisions WHERE kind = 'rule' AND item_id = 'r'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(rules, crate::revisions::POLICY_REVISION_CAP);
    }

    async fn versions(pool: &SqlitePool, name: &str) -> Vec<(i64, String)> {
        crate::revisions::agent_revisions(pool, name)
            .await
            .unwrap()
            .into_iter()
            .map(|r| (r.version, parse_agent(&r.body).unwrap().1))
            .collect()
    }

    /// Review round 2: a deleted and re-created agent goes on counting, so a
    /// version number always names one text.
    #[tokio::test]
    async fn r2_versions_continue_after_a_delete() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        for body in ["one", "two", "three"] {
            save_agent(&pool, dir.path(), validator(), body)
                .await
                .unwrap();
        }
        delete_agent(&pool, dir.path(), "spec-validator")
            .await
            .unwrap();
        save_agent(&pool, dir.path(), validator(), "three")
            .await
            .unwrap();
        assert_eq!(saved_version(&pool, "spec-validator").await.unwrap(), 4);
        let seen = versions(&pool, "spec-validator").await;
        assert_eq!(
            seen,
            vec![
                (1, "one".to_string()),
                (2, "two".to_string()),
                (3, "three".to_string()),
                (4, "three".to_string())
            ]
        );
    }

    /// Review round 2: every current version has its revision, also for rows
    /// from before revisions held versions, and a number that other text
    /// holds is not reused.
    #[tokio::test]
    async fn r2_the_current_version_always_has_its_revision() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        save_agent(&pool, dir.path(), validator(), "A")
            .await
            .unwrap();
        save_agent(&pool, dir.path(), validator(), "B")
            .await
            .unwrap();
        // As migration 54 leaves a project whose file changed by hand before:
        // the newest saved revision is "A" as version 1, the row holds "B".
        sqlx::query("DELETE FROM policy_revisions WHERE kind = 'agent' AND version = 2")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE policy_agents SET version = 1")
            .execute(&pool)
            .await
            .unwrap();
        let agent = get_agent(&pool, dir.path(), "spec-validator")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(agent.body, "B");
        assert_eq!(saved_version(&pool, "spec-validator").await.unwrap(), 2);
        assert_eq!(
            versions(&pool, "spec-validator").await,
            vec![(1, "A".to_string()), (2, "B".to_string())]
        );
        // A row with no revision at all gets one at its own number.
        sqlx::query("DELETE FROM policy_revisions WHERE kind = 'agent'")
            .execute(&pool)
            .await
            .unwrap();
        list_agents(&pool, dir.path()).await.unwrap();
        assert_eq!(
            versions(&pool, "spec-validator").await,
            vec![(2, "B".to_string())]
        );
        // A file changed outside Ax is the next version.
        let file = dir.path().join(".agents/agents/spec-validator.md");
        let text = std::fs::read_to_string(&file)
            .unwrap()
            .replace("\nB", "\nC");
        std::fs::write(&file, text).unwrap();
        list_agents(&pool, dir.path()).await.unwrap();
        assert_eq!(saved_version(&pool, "spec-validator").await.unwrap(), 3);
        assert_eq!(versions(&pool, "spec-validator").await.last().unwrap().0, 3);
    }

    /// Review round 3: in database mode a row whose file was changed later
    /// still gets the revision of the text it holds.
    #[tokio::test]
    async fn r3_heal_uses_the_row_text_in_database_mode() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        save_agent(&pool, dir.path(), validator(), "held")
            .await
            .unwrap();
        crate::config::write_project_policy_storage(dir.path(), PolicyStorage::Database).unwrap();
        let file = dir.path().join(".agents/agents/spec-validator.md");
        let text = std::fs::read_to_string(&file)
            .unwrap()
            .replace("held", "pulled");
        std::fs::write(&file, text).unwrap();
        sqlx::query("DELETE FROM policy_revisions WHERE kind = 'agent'")
            .execute(&pool)
            .await
            .unwrap();
        list_agents(&pool, dir.path()).await.unwrap();
        assert_eq!(
            versions(&pool, "spec-validator").await,
            vec![(1, "held".to_string())]
        );
    }

    /// Review round 2: a read does not need to create the lock file.
    #[tokio::test]
    async fn r2_a_read_needs_no_lock_file() {
        let dir = TempDir::new().unwrap();
        assert!(crate::write_lock::agent_file_lock_for_read(dir.path())
            .await
            .unwrap()
            .is_none());
        assert!(!dir.path().join(".ax").exists());
    }

    /// SPEC-04 R9: the IDE copy holds what the vendor reads, never what only
    /// Ax orchestration reads.
    #[tokio::test]
    async fn e1_the_ide_copy_leaves_out_orchestration_keys() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        let mut fm = validator();
        for (key, value) in [
            ("vendor", json!("claude-code")),
            ("permissions", json!({"filesystem": "read"})),
            ("budget", json!({"maxCostUsd": 1})),
            ("parent", json!("base")),
            ("disallowedTools", json!(["Bash"])),
            ("color", json!("blue")),
            ("memory", json!("project")),
            ("tags", json!(["quality"])),
            ("owner", json!("team")),
        ] {
            fm.properties.insert(key.into(), value);
        }
        save_agent(&pool, root, fm, "Body.").await.unwrap();
        let ide = std::fs::read_to_string(ide_path(root, "spec-validator")).unwrap();
        for gone in ["vendor:", "permissions:", "budget:", "parent:"] {
            assert!(!ide.contains(gone), "{gone} in {ide}");
        }
        // Claude Code's own `memory` (text) and metadata reach the IDE copy,
        // as before orchestration read these files (review round 1).
        for kept in [
            "disallowedTools:",
            "color: blue",
            "maxTurns: 30",
            "memory: project",
            "owner: team",
            "tags:",
        ] {
            assert!(ide.contains(kept), "{kept} not in {ide}");
        }
        let policy =
            std::fs::read_to_string(root.join(".agents/agents/spec-validator.md")).unwrap();
        assert!(policy.contains("vendor: claude-code") && policy.contains("parent: base"));
        // The orchestrator's memory selector (a map) stays out.
        let mut fm = validator();
        fm.properties
            .insert("memory".into(), json!({"tags": ["a"]}));
        save_agent(&pool, root, fm, "Body.").await.unwrap();
        let ide = std::fs::read_to_string(ide_path(root, "spec-validator")).unwrap();
        assert!(!ide.contains("memory"), "{ide}");
    }

    /// SPEC-04 R9 (AOO-04-10): switching an agent off removes the IDE copy
    /// Ax owns; a copy someone edited since stays, byte for byte.
    #[tokio::test]
    async fn e3_a_disabled_agent_loses_only_the_copy_ax_owns() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude/agents")).unwrap();
        for name in ["owned", "edited"] {
            save_agent(
                &pool,
                root,
                frontmatter(json!({"name": name, "description": "An agent"})),
                "Body.",
            )
            .await
            .unwrap();
            assert!(ide_path(root, name).exists(), "{name}");
        }
        std::fs::write(ide_path(root, "edited"), "my own words\n").unwrap();
        set_agent_enabled(&pool, root, "owned", false)
            .await
            .unwrap();
        set_agent_enabled(&pool, root, "edited", false)
            .await
            .unwrap();
        assert!(!ide_path(root, "owned").exists());
        assert_eq!(
            std::fs::read_to_string(ide_path(root, "edited")).unwrap(),
            "my own words\n"
        );
    }

    /// SPEC-04 R9 and R10: one writer. A hand-edited file is a conflict and
    /// keeps every byte; `force` takes over a regular file and never a link;
    /// a dry run writes nothing; a file another Ax writer left is adopted.
    #[cfg(unix)]
    #[tokio::test]
    async fn e2_sync_writes_only_what_ax_owns() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude/agents")).unwrap();
        let other = |name: &str| frontmatter(json!({"name": name, "description": "An agent"}));
        // Saved while the folder had a hand-written file in the way.
        std::fs::write(ide_path(root, "edited"), "my own words\n").unwrap();
        save_agent(&pool, root, other("edited"), "Body.")
            .await
            .unwrap();
        save_agent(&pool, root, other("mine"), "Body.")
            .await
            .unwrap();
        let elsewhere = root.join("elsewhere.md");
        std::fs::write(&elsewhere, "the link target\n").unwrap();
        std::fs::remove_file(ide_path(root, "mine")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, ide_path(root, "mine")).unwrap();

        let dry = export_agents(&pool, root, &[], false, true).await.unwrap();
        assert!(dry.iter().all(|item| !item.written), "{dry:?}");
        let items = export_agents(&pool, root, &[], false, false).await.unwrap();
        let status = |items: &[ExportItem], name: &str| {
            items
                .iter()
                .find(|i| i.agent == name)
                .map(|i| (i.status, i.written))
                .unwrap()
        };
        assert_eq!(status(&items, "edited"), ("conflict", false));
        assert_eq!(status(&items, "mine"), ("conflict", false));
        assert_eq!(
            std::fs::read_to_string(ide_path(root, "edited")).unwrap(),
            "my own words\n",
            "0 bytes changed in the hand-edited file"
        );

        let forced = export_agents(&pool, root, &[], true, false).await.unwrap();
        assert_eq!(status(&forced, "edited"), ("conflict", true));
        assert_eq!(
            status(&forced, "mine"),
            ("conflict", false),
            "a link is never forced"
        );
        assert_eq!(
            std::fs::read_to_string(&elsewhere).unwrap(),
            "the link target\n"
        );
        assert!(std::fs::read_to_string(ide_path(root, "edited"))
            .unwrap()
            .contains("name: edited"));
        let again = export_agents(&pool, root, &["edited".into()], false, false)
            .await
            .unwrap();
        assert_eq!(
            status(&again, "edited"),
            ("unchanged", false),
            "now Ax owns it"
        );

        // Adoption: a file with the expected bytes becomes Ax's.
        save_agent(&pool, root, other("old"), "Body.")
            .await
            .unwrap();
        std::fs::write(ide_path(root, "old"), "written by the old writer\n").unwrap();
        assert!(
            !adopt_export(&pool, root, "old", |b| b == b"something else")
                .await
                .unwrap()
        );
        assert!(
            adopt_export(&pool, root, "old", |b| b == b"written by the old writer\n")
                .await
                .unwrap()
        );
        let adopted = export_agents(&pool, root, &["old".into()], false, false)
            .await
            .unwrap();
        assert_eq!(status(&adopted, "old"), ("update", true));
    }

    #[tokio::test]
    async fn an_agent_round_trips_through_its_file() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let mut fm = validator();
        fm.properties.insert("color".into(), json!("blue"));
        let saved = save_agent(&pool, root, fm.clone(), "You are a validator.\n")
            .await
            .unwrap();
        assert!(saved.created);

        let file = root.join(".agents/agents/spec-validator.md");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("color: blue"), "{text}");
        let (read, body) = parse_agent(&text).unwrap();
        assert_eq!(read, fm);
        assert_eq!(body, "You are a validator.");

        let got = get_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(got.frontmatter, fm);
        assert_eq!(got.frontmatter.to_json()["color"], "blue");
        assert_eq!(got.body, "You are a validator.");

        let mut changed = fm.clone();
        changed.description = "Another description.".into();
        let again = save_agent(&pool, root, changed, "You are a validator.")
            .await
            .unwrap();
        assert!(!again.created);
        assert_eq!(
            std::fs::read_dir(root.join(".agents/agents"))
                .unwrap()
                .count(),
            1
        );
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("Another description."));
    }

    #[test]
    fn agent_names_and_fields_are_validated() {
        let base = json!({ "name": "ok", "description": "d" });
        let with = |key: &str, val: Value| {
            let mut v = base.clone();
            v[key] = val;
            AgentFrontmatter::from_json(&v)
        };
        for bad in ["", "Has-Upper", "has space", "under_score", "a/b", "../x"] {
            assert_eq!(
                with("name", json!(bad)).unwrap_err(),
                AGENT_NAME_RULE,
                "{bad}"
            );
        }
        assert_eq!(
            with("name", json!("a".repeat(65))).unwrap_err(),
            AGENT_NAME_RULE
        );
        assert!(with("name", json!("a".repeat(64))).is_ok());
        assert_eq!(
            with("description", Value::Null).unwrap_err(),
            "description is required"
        );
        assert_eq!(
            with("description", json!("  ")).unwrap_err(),
            "description is required"
        );
        for bad in [json!(0), json!(-1), json!(1.5), json!("30"), json!(true)] {
            assert_eq!(
                with("maxTurns", bad.clone()).unwrap_err(),
                "maxTurns must be a positive whole number",
                "{bad}"
            );
        }
        assert_eq!(with("maxTurns", json!(1)).unwrap().max_turns, Some(1));
        assert_eq!(with("model", json!(3)).unwrap_err(), "model must be text");
        assert_eq!(
            with("tools", json!([1])).unwrap_err(),
            "tools must be text or a list of names"
        );
        assert_eq!(
            with("enabled", json!("yes")).unwrap_err(),
            "enabled must be true or false"
        );
        assert_eq!(
            with("scope", json!("company")).unwrap_err(),
            "scope must be project"
        );
        assert_eq!(
            with("status", json!("maybe")).unwrap_err(),
            "status must be approved, pending, or rejected"
        );
        assert!(with("tools", json!(["Read", "Grep"])).is_ok());
    }

    #[tokio::test]
    async fn a_rule_a_skill_and_an_agent_may_share_an_id() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let store = crate::store::PolicyStore::new(pool.clone(), root.to_path_buf());
        let rule = crate::parse::parse_rule_file(
            Path::new("review.mdc"),
            "---\nid: review\nlevel: INFO\nalwaysApply: true\n---\n\nRule body.\n",
        )
        .unwrap();
        store.save_rule(rule.frontmatter, rule.body).await.unwrap();
        let skill = crate::parse::parse_skill_file(
            Path::new("SKILL.md"),
            "---\nname: review\ndescription: A skill.\n---\n\nSkill body.\n",
        )
        .unwrap();
        store
            .save_skill(skill.frontmatter, skill.body)
            .await
            .unwrap();
        let agent = frontmatter(json!({ "name": "review", "description": "An agent." }));
        save_agent(&pool, root, agent, "Agent body.").await.unwrap();

        // Each is read on its own.
        assert!(store
            .get_rule_doc("review")
            .await
            .unwrap()
            .unwrap()
            .body
            .contains("Rule body."));
        assert!(store
            .get_skill_doc("review")
            .await
            .unwrap()
            .unwrap()
            .body
            .contains("Skill body."));
        assert_eq!(
            get_agent(&pool, root, "review")
                .await
                .unwrap()
                .unwrap()
                .body,
            "Agent body."
        );

        // Disabling and deleting the agent leaves the rule and the skill.
        set_agent_enabled(&pool, root, "review", false)
            .await
            .unwrap()
            .unwrap();
        assert!(
            store
                .get_rule_doc("review")
                .await
                .unwrap()
                .unwrap()
                .frontmatter
                .enabled
        );
        assert!(
            store
                .get_skill_doc("review")
                .await
                .unwrap()
                .unwrap()
                .frontmatter
                .enabled
        );
        assert!(delete_agent(&pool, root, "review").await.unwrap().is_some());
        assert!(get_agent(&pool, root, "review").await.unwrap().is_none());
        assert!(store.get_rule_doc("review").await.unwrap().is_some());
        assert!(store.get_skill_doc("review").await.unwrap().is_some());

        // Deleting the rule leaves a new agent of that name.
        let agent = frontmatter(json!({ "name": "review", "description": "An agent." }));
        save_agent(&pool, root, agent, "Agent body.").await.unwrap();
        assert!(store.delete_rule("review").await.unwrap());
        assert!(get_agent(&pool, root, "review").await.unwrap().is_some());
        assert!(delete_agent(&pool, root, "review").await.unwrap().is_some());
        assert!(delete_agent(&pool, root, "review").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn index_reports_a_broken_agent_file_and_keeps_the_rest() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let folder = root.join(".agents/agents");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("good.md"),
            "---\nname: good\ndescription: Fine.\n---\n\nBody.\n",
        )
        .unwrap();
        std::fs::write(
            folder.join("broken.md"),
            "---\nname: [unclosed\n---\n\nBody.\n",
        )
        .unwrap();
        std::fs::write(
            folder.join("no-description.md"),
            "---\nname: no-description\n---\n\nBody.\n",
        )
        .unwrap();
        std::fs::write(folder.join("notes.txt"), "not an agent").unwrap();

        let result = index_agents(&pool, root, false).await.unwrap();
        assert_eq!(result.agents_indexed, 1);
        let skipped: Vec<&str> = result
            .skipped
            .iter()
            .map(|s| Path::new(&s.path).file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(skipped, ["broken.md", "no-description.md"]);
        assert_eq!(result.skipped[1].reason, "description is required");
        let AgentList { agents, .. } = list_agents(&pool, root).await.unwrap();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].frontmatter.name, "good");

        // A file removed by hand takes its row with it.
        std::fs::remove_file(folder.join("good.md")).unwrap();
        assert_eq!(
            index_agents(&pool, root, false)
                .await
                .unwrap()
                .agents_indexed,
            0
        );
    }

    #[tokio::test]
    async fn agents_follow_the_storage_mode() {
        let (dir, pool) = project(PolicyStorage::Database).await;
        let root = dir.path();
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        assert!(!root.join(".agents/agents/spec-validator.md").exists());
        // An index pass without force keeps a database row that has no file.
        assert_eq!(
            index_agents(&pool, root, false)
                .await
                .unwrap()
                .agents_indexed,
            1
        );
        let got = get_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(got.frontmatter, validator());
        set_agent_enabled(&pool, root, "spec-validator", false)
            .await
            .unwrap()
            .unwrap();
        assert!(
            !get_agent(&pool, root, "spec-validator")
                .await
                .unwrap()
                .unwrap()
                .frontmatter
                .enabled
        );
        assert!(delete_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .is_some());
        assert!(get_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn an_absent_ide_file_is_written_and_owned() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        let saved = save_agent(&pool, root, validator(), "First body.")
            .await
            .unwrap();
        assert_eq!(saved.export.state, "written");
        assert_eq!(
            saved.export.path.as_deref(),
            Some(".claude/agents/spec-validator.md")
        );
        let ide = ide_path(root, "spec-validator");
        let text = std::fs::read_to_string(&ide).unwrap();
        assert!(text.contains("First body."));
        assert!(text.contains("tools: Read, Grep, Glob"));
        assert!(!text.contains("enabled:"), "{text}");

        // Owned: the next save replaces it.
        let again = save_agent(&pool, root, validator(), "Second body.")
            .await
            .unwrap();
        assert_eq!(again.export.state, "written");
        assert!(std::fs::read_to_string(&ide)
            .unwrap()
            .contains("Second body."));
        let listed = get_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(agent_export_state(root, &listed).state, "written");
    }

    #[tokio::test]
    async fn disable_and_delete_remove_only_an_owned_ide_file() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        let ide = ide_path(root, "spec-validator");
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        assert!(ide.is_file());

        let off = set_agent_enabled(&pool, root, "spec-validator", false)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(off.export.state, "none");
        assert!(!ide.exists());
        let policy =
            std::fs::read_to_string(root.join(".agents/agents/spec-validator.md")).unwrap();
        assert!(policy.contains("enabled: false"));

        let on = set_agent_enabled(&pool, root, "spec-validator", true)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(on.export.state, "written");
        assert!(ide.is_file());
        assert_eq!(
            delete_agent(&pool, root, "spec-validator")
                .await
                .unwrap()
                .unwrap()
                .export
                .state,
            "none"
        );
        assert!(!ide.exists());

        // A file Ax does not own stays through disable and delete.
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        std::fs::write(&ide, "edited by hand").unwrap();
        let off = set_agent_enabled(&pool, root, "spec-validator", false)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(off.export.state, "conflict");
        assert_eq!(std::fs::read_to_string(&ide).unwrap(), "edited by hand");
        delete_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(std::fs::read_to_string(&ide).unwrap(), "edited by hand");
    }

    #[tokio::test]
    async fn an_edited_ide_file_is_a_conflict_and_is_left_alone() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        let ide = ide_path(root, "spec-validator");
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        std::fs::write(&ide, "edited by hand").unwrap();

        let saved = save_agent(&pool, root, validator(), "New body.")
            .await
            .unwrap();
        assert_eq!(saved.export.state, "conflict");
        assert_eq!(
            saved.export.path.as_deref(),
            Some(".claude/agents/spec-validator.md")
        );
        assert_eq!(std::fs::read_to_string(&ide).unwrap(), "edited by hand");
        // The save in the policy folder still succeeded.
        let policy =
            std::fs::read_to_string(root.join(".agents/agents/spec-validator.md")).unwrap();
        assert!(policy.contains("New body."));

        // A file that was there before Ax ever wrote one is a conflict too.
        std::fs::write(
            ide_path(root, "other"),
            "---\nname: other\ndescription: Mine.\n---\n\nMine.\n",
        )
        .unwrap();
        let other = frontmatter(json!({ "name": "other", "description": "Ax's." }));
        let saved = save_agent(&pool, root, other, "Ax's body.").await.unwrap();
        assert_eq!(saved.export.state, "conflict");
        assert!(std::fs::read_to_string(ide_path(root, "other"))
            .unwrap()
            .contains("Mine."));
    }

    #[tokio::test]
    async fn unmanaged_ide_files_are_listed_and_imported_on_request() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude/agents")).unwrap();
        // Laid out the way a person writes it, not the way Ax would: an import
        // that rewrote the file would change these bytes.
        let original = "---\n# written by hand\ncolor: green\ntools: Read, Edit\nname: website-maintainer\ndescription: 'Keeps the site: accurate'\n---\nYou maintain the site.\n\n";
        let ide = ide_path(root, "website-maintainer");
        std::fs::write(&ide, original).unwrap();
        save_agent(&pool, root, validator(), "Body.").await.unwrap();

        let AgentList {
            agents, unmanaged, ..
        } = list_agents(&pool, root).await.unwrap();
        assert_eq!(agents.len(), 1);
        assert_eq!(
            unmanaged,
            [UnmanagedAgent {
                name: "website-maintainer".into(),
                path: ".claude/agents/website-maintainer.md".into()
            }]
        );
        // Nothing is imported without the action.
        assert!(!root.join(".agents/agents/website-maintainer.md").exists());

        let imported = import_agent(&pool, root, "website-maintainer")
            .await
            .unwrap();
        assert!(imported.created);
        assert_eq!(
            imported.agent.frontmatter.description,
            "Keeps the site: accurate"
        );
        assert_eq!(imported.agent.frontmatter.tools, Some(json!("Read, Edit")));
        assert_eq!(imported.agent.frontmatter.properties["color"], "green");
        assert_eq!(imported.agent.body, "You maintain the site.");
        assert_eq!(imported.export.state, "written");
        // The file itself is not changed by the import.
        assert_eq!(std::fs::read_to_string(&ide).unwrap(), original);
        assert!(root.join(".agents/agents/website-maintainer.md").is_file());
        let AgentList { unmanaged, .. } = list_agents(&pool, root).await.unwrap();
        assert!(unmanaged.is_empty());

        // Owned now: a later save replaces the IDE file.
        let mut fm = imported.agent.frontmatter.clone();
        fm.description = "Changed.".into();
        let saved = save_agent(&pool, root, fm, "You maintain the site.")
            .await
            .unwrap();
        assert_eq!(saved.export.state, "written");
        assert!(std::fs::read_to_string(&ide).unwrap().contains("Changed."));

        assert_eq!(
            import_agent(&pool, root, "website-maintainer")
                .await
                .unwrap_err(),
            "agent already in policy: website-maintainer"
        );
        assert_eq!(
            import_agent(&pool, root, "missing").await.unwrap_err(),
            "no file .claude/agents/missing.md"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn paths_outside_the_agents_folder_and_links_are_refused() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude/agents")).unwrap();
        let outside = TempDir::new().unwrap();
        let secret = outside.path().join("secret.md");
        std::fs::write(
            &secret,
            "---\nname: linked\ndescription: Outside.\n---\n\nSecret.\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(&secret, ide_path(root, "linked")).unwrap();

        for bad in ["../x", "a/b", "..", "linked/../x"] {
            assert_eq!(
                import_agent(&pool, root, bad).await.unwrap_err(),
                AGENT_NAME_RULE,
                "{bad}"
            );
        }
        // A link is not read on import and not listed as unmanaged.
        assert!(import_agent(&pool, root, "linked")
            .await
            .unwrap_err()
            .contains("symbolic link"));
        assert!(list_agents(&pool, root).await.unwrap().unmanaged.is_empty());

        // A link is not written through or removed on save, disable and delete.
        let linked = frontmatter(json!({ "name": "linked", "description": "Ax's." }));
        let saved = save_agent(&pool, root, linked, "Ax's body.").await.unwrap();
        assert_eq!(saved.export.state, "conflict");
        delete_agent(&pool, root, "linked").await.unwrap().unwrap();
        assert!(std::fs::read_to_string(&secret)
            .unwrap()
            .contains("Secret."));
        assert!(std::fs::symlink_metadata(ide_path(root, "linked")).is_ok());
    }

    #[tokio::test]
    async fn nothing_is_written_without_a_claude_folder() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let saved = save_agent(&pool, root, validator(), "Body.").await.unwrap();
        assert_eq!(saved.export.state, "none");
        assert_eq!(
            saved.export.reason.as_deref(),
            Some("no Claude Code folder in this project")
        );
        assert!(!root.join(".claude").exists());
        assert!(root.join(".agents/agents/spec-validator.md").is_file());
        assert!(list_agents(&pool, root).await.unwrap().unmanaged.is_empty());
        assert!(import_agent(&pool, root, "other").await.is_err());
    }

    /// Review finding 1: a switch from database to files writes the agents out,
    /// and the database text wins over an older file.
    #[tokio::test]
    async fn a_switch_from_database_to_files_keeps_every_agent() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let file = root.join(".agents/agents/spec-validator.md");
        save_agent(&pool, root, validator(), "Files body.")
            .await
            .unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        save_agent(&pool, root, validator(), "Database body.")
            .await
            .unwrap();
        let other =
            frontmatter(json!({ "name": "db-only", "description": "Made in database mode." }));
        save_agent(&pool, root, other, "Only in the database.")
            .await
            .unwrap();
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("Files body."));
        assert!(!root.join(".agents/agents/db-only.md").exists());

        // Switched back however (here: the setting alone), nothing is lost.
        crate::config::write_project_policy_storage(root, PolicyStorage::Files).unwrap();
        let AgentList { agents, .. } = list_agents(&pool, root).await.unwrap();
        let names: Vec<&str> = agents.iter().map(|a| a.frontmatter.name.as_str()).collect();
        assert_eq!(names, ["db-only", "spec-validator"]);
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("Database body."));
        assert!(
            std::fs::read_to_string(root.join(".agents/agents/db-only.md"))
                .unwrap()
                .contains("Only in the database.")
        );
        // From now on the files are the truth again: one removed by hand is gone.
        std::fs::remove_file(root.join(".agents/agents/db-only.md")).unwrap();
        assert!(get_agent(&pool, root, "db-only").await.unwrap().is_none());
    }

    /// Review finding 2: a policy file that cannot be read keeps its row and
    /// the hash of its IDE file, and is never written over.
    #[tokio::test]
    async fn a_broken_or_unknown_policy_file_is_never_written_over() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        let policy = root.join(".agents/agents/spec-validator.md");
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        let good = std::fs::read_to_string(&policy).unwrap();

        let broken = "---\nname: [half edited\n---\n\nMy work in progress.\n";
        std::fs::write(&policy, broken).unwrap();
        let result = index_agents(&pool, root, false).await.unwrap();
        assert_eq!(result.skipped.len(), 1);
        assert!(result.skipped[0].kept);
        let AgentList {
            agents, unmanaged, ..
        } = list_agents(&pool, root).await.unwrap();
        assert_eq!(agents.len(), 1, "the row stays");
        assert!(
            unmanaged.is_empty(),
            "the IDE file stays owned, not offered for import"
        );
        assert!(import_agent(&pool, root, "spec-validator").await.is_err());
        let refused = save_agent(&pool, root, validator(), "Ax's body.")
            .await
            .unwrap_err();
        assert!(refused.contains("cannot be read"), "{refused}");
        assert!(set_agent_enabled(&pool, root, "spec-validator", false)
            .await
            .is_err());
        assert_eq!(std::fs::read_to_string(&policy).unwrap(), broken);

        // Fixed by hand: Ax picks it up, still owns its IDE file, and saves again.
        std::fs::write(&policy, &good).unwrap();
        let saved = save_agent(&pool, root, validator(), "Next body.")
            .await
            .unwrap();
        assert_eq!(saved.export.state, "written");

        // A file with no row (never readable): import and a new save both refuse.
        let other = root.join(".agents/agents/other.md");
        std::fs::write(&other, "not an agent at all").unwrap();
        std::fs::write(
            ide_path(root, "other"),
            "---\nname: other\ndescription: In the IDE.\n---\n\nIDE body.\n",
        )
        .unwrap();
        assert!(import_agent(&pool, root, "other")
            .await
            .unwrap_err()
            .contains("cannot be read"));
        let new_one = frontmatter(json!({ "name": "other", "description": "New." }));
        assert!(save_agent(&pool, root, new_one, "New.").await.is_err());
        assert_eq!(
            std::fs::read_to_string(&other).unwrap(),
            "not an agent at all"
        );
    }

    /// Review finding 3: no write or read through a link in the policy folder.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_in_the_policy_folder_is_not_followed() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let outside = TempDir::new().unwrap();
        let target = outside.path().join("bashrc");
        std::fs::write(
            &target,
            "---\nname: linked\ndescription: Outside.\n---\n\nOutside.\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join(".agents/agents")).unwrap();
        std::os::unix::fs::symlink(&target, root.join(".agents/agents/linked.md")).unwrap();

        let result = index_agents(&pool, root, false).await.unwrap();
        assert_eq!(result.agents_indexed, 0, "a linked file is not read");
        assert!(result.skipped[0].reason.contains("symbolic link"));
        let linked = frontmatter(json!({ "name": "linked", "description": "Ax's." }));
        let refused = save_agent(&pool, root, linked, "Ax's text.")
            .await
            .unwrap_err();
        assert!(refused.contains("symbolic link"), "{refused}");
        assert!(std::fs::read_to_string(&target)
            .unwrap()
            .contains("Outside."));

        // A linked folder is not written into either.
        let linked_root = TempDir::new().unwrap();
        std::fs::create_dir_all(linked_root.path().join(".ax")).unwrap();
        let elsewhere = TempDir::new().unwrap();
        std::fs::create_dir_all(linked_root.path().join(".agents")).unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), linked_root.path().join(".agents/agents"))
            .unwrap();
        let db = ax_db::Database::open(&linked_root.path().join(".ax/ax.db"))
            .await
            .unwrap();
        assert!(
            save_agent(db.pool(), linked_root.path(), validator(), "Body.")
                .await
                .is_err()
        );
        assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }

    /// Review finding 4: the agent is saved even when its IDE file cannot be
    /// written, and the answer says why.
    #[tokio::test]
    async fn a_failed_ide_write_does_not_fail_the_save() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        // `.claude/agents` is a file, so no file can be made inside it.
        std::fs::write(root.join(".claude/agents"), "in the way").unwrap();
        let saved = save_agent(&pool, root, validator(), "Body.").await.unwrap();
        assert_eq!(saved.export.state, "conflict");
        assert!(saved
            .export
            .reason
            .as_deref()
            .unwrap()
            .contains("could not be changed"));
        assert!(root.join(".agents/agents/spec-validator.md").is_file());
        assert!(get_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .is_some());
    }

    /// Review findings 5, 6, 8 and 9.
    #[tokio::test]
    async fn delete_import_and_listing_follow_the_spec() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude/agents")).unwrap();

        // 6: an imported disabled agent leaves the IDE folder (C3).
        let off = ide_path(root, "sleeper");
        std::fs::write(
            &off,
            "---\nname: sleeper\ndescription: Off.\nenabled: false\n---\n\nZzz.\n",
        )
        .unwrap();
        let imported = import_agent(&pool, root, "sleeper").await.unwrap();
        assert!(!imported.agent.frontmatter.enabled);
        assert_eq!(imported.export.state, "none");
        assert!(!off.exists());

        // 8: a file whose name cannot be an agent is not offered for import.
        std::fs::write(ide_path(root, "code_reviewer"), "x").unwrap();
        std::fs::write(ide_path(root, "Upper"), "x").unwrap();
        assert!(list_agents(&pool, root).await.unwrap().unmanaged.is_empty());

        // 9: an empty value and a `properties` key round-trip.
        let fm = frontmatter(json!({
            "name": "keeps-all", "description": "d", "color": null,
            "properties": { "a": 1 }, "list": ["x, y", "z"]
        }));
        save_agent(&pool, root, fm.clone(), "Body.").await.unwrap();
        let got = get_agent(&pool, root, "keeps-all").await.unwrap().unwrap();
        assert_eq!(got.frontmatter, fm);
        assert_eq!(got.frontmatter.to_json()["color"], Value::Null);

        // 5: a delete is in the project's policy history.
        delete_agent(&pool, root, "keeps-all")
            .await
            .unwrap()
            .unwrap();
        let events =
            crate::history::read_events(&crate::history::project_history_path(root)).unwrap();
        assert_eq!(
            crate::history::latest(&events, "agent", "agents/keeps-all.md"),
            Some("removed")
        );
    }

    /// Review round 2, findings 1 and 5: Ax only writes over a policy file that
    /// is still what it last wrote or read, and a forced index imports a file
    /// only when the file itself changed.
    #[tokio::test]
    async fn database_and_file_changes_never_overwrite_each_other() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let file = root.join(".agents/agents/spec-validator.md");
        save_agent(&pool, root, validator(), "Files body.")
            .await
            .unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        save_agent(&pool, root, validator(), "Database body.")
            .await
            .unwrap();

        // 5: a forced index keeps the database edit while the file is unchanged.
        index_agents(&pool, root, true).await.unwrap();
        assert_eq!(
            get_agent(&pool, root, "spec-validator")
                .await
                .unwrap()
                .unwrap()
                .body,
            "Database body."
        );

        // 1: a teammate changes the file; the switch back writes over nothing.
        let theirs = std::fs::read_to_string(&file)
            .unwrap()
            .replace("Files body.", "Teammate body.");
        std::fs::write(&file, &theirs).unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Files).unwrap();
        let listed = list_agents(&pool, root).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
        assert_eq!(
            listed.agents[0].body, "Database body.",
            "the database row is kept as well"
        );
        assert!(listed.problems[0]
            .reason
            .contains("changed in the database and in this file"));
        assert_eq!(listed.problems[0].path, ".agents/agents/spec-validator.md");
        // Removing the file resolves it: the database text is written out.
        std::fs::remove_file(&file).unwrap();
        let listed = list_agents(&pool, root).await.unwrap();
        assert!(listed.problems.is_empty());
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("Database body."));

        // 5, the other way: in database mode a forced index imports a file that changed.
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        let edited = std::fs::read_to_string(&file)
            .unwrap()
            .replace("Database body.", "Edited on disk.");
        std::fs::write(&file, edited).unwrap();
        index_agents(&pool, root, true).await.unwrap();
        assert_eq!(
            get_agent(&pool, root, "spec-validator")
                .await
                .unwrap()
                .unwrap()
                .body,
            "Edited on disk."
        );
    }

    /// Review round 2, findings 2 and 8: one file that cannot be written or a
    /// history that cannot be written never stops the other operations.
    #[tokio::test]
    async fn one_bad_file_does_not_stop_the_rest() {
        let (dir, pool) = project(PolicyStorage::Database).await;
        let root = dir.path();
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        let other = frontmatter(json!({ "name": "other", "description": "Fine." }));
        save_agent(&pool, root, other, "Fine.").await.unwrap();
        // Something that is not a file is where the policy file must go.
        std::fs::create_dir_all(root.join(".agents/agents/spec-validator.md")).unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Files).unwrap();

        let listed = list_agents(&pool, root).await.unwrap();
        assert_eq!(listed.agents.len(), 2);
        assert_eq!(listed.problems.len(), 1, "{:?}", listed.problems);
        assert!(root.join(".agents/agents/other.md").is_file());
        assert!(get_agent(&pool, root, "other").await.unwrap().is_some());

        // A history that cannot be written does not turn a delete into an error.
        std::fs::create_dir_all(crate::history::project_history_path(root)).unwrap();
        assert!(delete_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .is_some());
        assert!(get_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .is_none());
    }

    /// Review round 2, findings 3 and 4: a linked policy folder is reported,
    /// keeps every agent, and nothing is removed through it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_linked_policy_folder_keeps_every_agent_and_loses_no_file() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        let other =
            frontmatter(json!({ "name": "other", "description": "Made in database mode." }));
        save_agent(&pool, root, other, "Body.").await.unwrap();

        // The folder becomes a link to a place that has files with these names.
        let elsewhere = TempDir::new().unwrap();
        std::fs::rename(root.join(".agents/agents"), elsewhere.path().join("agents")).unwrap();
        std::os::unix::fs::symlink(elsewhere.path().join("agents"), root.join(".agents/agents"))
            .unwrap();
        std::fs::write(elsewhere.path().join("agents/other.md"), "not Ax's").unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Files).unwrap();

        let listed = list_agents(&pool, root).await.unwrap();
        assert_eq!(listed.agents.len(), 2, "nothing is dropped");
        assert!(listed.problems[0].reason.contains("symbolic link"));
        delete_agent(&pool, root, "other").await.unwrap().unwrap();
        delete_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(elsewhere.path().join("agents/other.md")).unwrap(),
            "not Ax's"
        );
        assert!(elsewhere.path().join("agents/spec-validator.md").is_file());
    }

    /// Review round 2, findings 4 and 6: a file removed outside Ax takes the IDE
    /// copy Ax wrote with it; an agent deleted in database mode stays deleted.
    #[tokio::test]
    async fn removed_files_and_deleted_agents_stay_gone() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        assert!(ide_path(root, "spec-validator").is_file());
        std::fs::remove_file(root.join(".agents/agents/spec-validator.md")).unwrap();
        let listed = list_agents(&pool, root).await.unwrap();
        assert!(listed.agents.is_empty());
        assert!(
            !ide_path(root, "spec-validator").exists(),
            "the IDE copy Ax owned goes too"
        );
        assert!(listed.unmanaged.is_empty());

        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        delete_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .unwrap();
        assert!(!root.join(".agents/agents/spec-validator.md").exists());
        crate::config::write_project_policy_storage(root, PolicyStorage::Files).unwrap();
        assert!(
            list_agents(&pool, root).await.unwrap().agents.is_empty(),
            "it does not come back"
        );
    }

    /// Review round 3, finding 1: a policy file changed by a pull changes the
    /// IDE copy too, and a new one arriving by a pull gets one.
    #[tokio::test]
    async fn a_pulled_change_reaches_the_ide_folder() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        let policy = root.join(".agents/agents/spec-validator.md");
        let ide = ide_path(root, "spec-validator");
        save_agent(&pool, root, validator(), "Old body.")
            .await
            .unwrap();

        let pulled = std::fs::read_to_string(&policy)
            .unwrap()
            .replace("Old body.", "Pulled body.");
        std::fs::write(&policy, &pulled).unwrap();
        list_agents(&pool, root).await.unwrap();
        assert!(std::fs::read_to_string(&ide)
            .unwrap()
            .contains("Pulled body."));

        std::fs::write(&policy, pulled.replace("enabled: true", "enabled: false")).unwrap();
        list_agents(&pool, root).await.unwrap();
        assert!(!ide.exists(), "a disabled agent leaves the IDE folder");

        std::fs::write(
            root.join(".agents/agents/newcomer.md"),
            "---\nname: newcomer\ndescription: Came by a pull.\n---\n\nNew.\n",
        )
        .unwrap();
        let listed = list_agents(&pool, root).await.unwrap();
        assert_eq!(
            agent_export_state(
                root,
                listed
                    .agents
                    .iter()
                    .find(|a| a.frontmatter.name == "newcomer")
                    .unwrap()
            )
            .state,
            "written"
        );
        assert!(ide_path(root, "newcomer").is_file());
    }

    /// Review round 3, finding 2: a folder that cannot be listed removes nothing.
    #[tokio::test]
    async fn a_folder_that_cannot_be_listed_removes_nothing() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        let folder = root.join(".agents/agents");
        std::fs::rename(&folder, root.join("moved-away")).unwrap();
        std::fs::write(&folder, "a file where the folder was").unwrap();

        let listed = list_agents(&pool, root).await.unwrap();
        assert_eq!(listed.agents.len(), 1);
        assert!(
            listed.problems[0].reason.contains("cannot be listed"),
            "{:?}",
            listed.problems
        );
        assert!(
            ide_path(root, "spec-validator").is_file(),
            "the IDE copy stays"
        );
    }

    /// Review round 3, finding 3: a forced index in database mode does not take
    /// a changed file over a database save the file never got.
    #[tokio::test]
    async fn a_forced_index_holds_a_file_and_a_row_that_both_changed() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let policy = root.join(".agents/agents/spec-validator.md");
        save_agent(&pool, root, validator(), "Files body.")
            .await
            .unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        save_agent(&pool, root, validator(), "Database body.")
            .await
            .unwrap();
        let edited = std::fs::read_to_string(&policy)
            .unwrap()
            .replace("Files body.", "Hand edit.");
        std::fs::write(&policy, &edited).unwrap();

        let result = index_agents(&pool, root, true).await.unwrap();
        assert!(result.skipped[0]
            .reason
            .contains("changed in the database and in this file"));
        assert_eq!(
            get_agent(&pool, root, "spec-validator")
                .await
                .unwrap()
                .unwrap()
                .body,
            "Database body."
        );
        assert_eq!(std::fs::read_to_string(&policy).unwrap(), edited);
    }

    /// Review round 3, findings 4 and 5: delete says when it leaves the policy
    /// file, and a row from before migration 49 still owns its own file.
    #[tokio::test]
    async fn delete_reports_a_file_it_leaves_and_owns_files_from_older_rows() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let policy = root.join(".agents/agents/spec-validator.md");
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        std::fs::write(&policy, "changed outside Ax").unwrap();
        let deleted = delete_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .unwrap();
        assert!(deleted
            .policy_file_left
            .unwrap()
            .contains("changed outside Ax"));
        assert_eq!(
            std::fs::read_to_string(&policy).unwrap(),
            "changed outside Ax"
        );
        std::fs::remove_file(&policy).unwrap();

        // A row indexed before migration 49 has no file hash.
        crate::config::write_project_policy_storage(root, PolicyStorage::Files).unwrap();
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        sqlx::query("UPDATE policy_agents SET file_hash = NULL")
            .execute(&pool)
            .await
            .unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        let deleted = delete_agent(&pool, root, "spec-validator")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(deleted.policy_file_left, None);
        assert!(!policy.exists());
        crate::config::write_project_policy_storage(root, PolicyStorage::Files).unwrap();
        assert!(list_agents(&pool, root).await.unwrap().agents.is_empty());
    }

    /// An unchanged policy file is not indexed again: the row, its revision
    /// history and the IDE copy stay as they are on every pass.
    #[tokio::test]
    async fn an_unchanged_file_is_not_indexed_again() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        let stamp = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT updated_at FROM policy_agents WHERE name = 'spec-validator'",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        };
        let before = stamp().await;
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        list_agents(&pool, root).await.unwrap();
        index_agents(&pool, root, true).await.unwrap();
        assert_eq!(stamp().await, before);
    }

    /// Review round 4, finding 1: a save in database mode keeps the hash Ax
    /// owned the file by before the save, and a new agent owns no file.
    #[tokio::test]
    async fn database_saves_keep_the_ownership_they_had() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let policy = root.join(".agents/agents/spec-validator.md");
        // A row indexed from its file before migration 49.
        save_agent(&pool, root, validator(), "Version one.")
            .await
            .unwrap();
        sqlx::query("UPDATE policy_agents SET file_hash = NULL")
            .execute(&pool)
            .await
            .unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        save_agent(&pool, root, validator(), "Version two.")
            .await
            .unwrap();
        crate::config::write_project_policy_storage(root, PolicyStorage::Files).unwrap();
        let listed = list_agents(&pool, root).await.unwrap();
        assert!(
            listed.problems.is_empty(),
            "no false conflict: {:?}",
            listed.problems
        );
        assert!(std::fs::read_to_string(&policy)
            .unwrap()
            .contains("Version two."));

        // A new agent made in database mode owns no file, even one with its exact text.
        crate::config::write_project_policy_storage(root, PolicyStorage::Database).unwrap();
        let fm = frontmatter(json!({ "name": "fresh", "description": "Made in database mode." }));
        let saved = save_agent(&pool, root, fm, "Fresh.").await.unwrap();
        let theirs = root.join(".agents/agents/fresh.md");
        std::fs::write(&theirs, &saved.agent.raw).unwrap();
        let deleted = delete_agent(&pool, root, "fresh").await.unwrap().unwrap();
        assert!(deleted.policy_file_left.is_some());
        assert!(theirs.is_file(), "a file Ax never wrote is not removed");
    }

    /// Review round 4, finding 2: a policy file that cannot be removed does not
    /// fail the delete; the answer names it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_policy_file_that_cannot_be_removed_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        save_agent(&pool, root, validator(), "Body.").await.unwrap();
        let folder = root.join(".agents/agents");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        let deleted = delete_agent(&pool, root, "spec-validator").await;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let deleted = deleted.unwrap().unwrap();
        assert!(deleted
            .policy_file_left
            .unwrap()
            .contains("could not be removed"));
        assert_eq!(deleted.export.state, "none", "the IDE copy went");
        assert!(!ide_path(root, "spec-validator").exists());
    }

    /// Property: for any valid frontmatter and body, save then get returns the
    /// same values. The cases come from a small fixed-seed generator.
    #[tokio::test]
    async fn save_then_get_returns_the_same_values() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let texts = [
            "plain",
            "with: colon",
            "# hash",
            "\"quoted\"",
            "it's",
            "true",
            "123",
            "null",
            "multi\nline",
            "  spaces  kept inside",
            "tab\there",
            "back\\slash",
            "ünïcödé ✓",
            "- dash",
            "{brace}",
            "[bracket]",
            "a | b > c",
            "@at `tick` %pct",
            "~",
            "---",
        ];
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as usize) % n
        };
        for case in 0..60 {
            let name = format!("agent-{case}");
            let mut value = json!({ "name": name, "description": texts[next(texts.len())] });
            if next(2) == 0 {
                value["model"] = json!(texts[next(texts.len())].trim());
            }
            match next(3) {
                0 => value["tools"] = json!(texts[next(texts.len())]),
                1 => value["tools"] = json!([texts[next(texts.len())], texts[next(texts.len())]]),
                _ => {}
            }
            if next(2) == 0 {
                value["maxTurns"] = json!(1 + next(500));
            }
            value["enabled"] = json!(next(2) == 0);
            if next(2) == 0 {
                value["color"] = json!(texts[next(texts.len())]);
                value["nested"] =
                    json!({ "list": [1, texts[next(texts.len())]], "flag": next(2) == 0 });
            }
            let Ok(fm) = AgentFrontmatter::from_json(&value) else {
                // A blank description, model or tools is not valid input.
                continue;
            };
            let body = format!("Body {case}\n\n{}\n", texts[next(texts.len())]);
            save_agent(&pool, root, fm.clone(), &body).await.unwrap();
            let got = get_agent(&pool, root, &name).await.unwrap().unwrap();
            assert_eq!(got.frontmatter, fm, "case {case}: {value}");
            assert_eq!(got.body, body.trim(), "case {case}");
            // The file reads back the same, too.
            let text = std::fs::read_to_string(agent_file(root, &name)).unwrap();
            let (read, read_body) = parse_agent(&text).unwrap();
            assert_eq!(read, fm, "case {case}: {text}");
            assert_eq!(read_body, body.trim(), "case {case}");
        }
    }

    #[tokio::test]
    async fn found_files_are_imported_copied_or_moved() {
        let (dir, pool) = project(PolicyStorage::Files).await;
        let root = dir.path();
        let put = |rel: &str, text: &str| {
            let file = root.join(rel);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        put(
            ".claude/agents/team/Code_Reviewer.md",
            "---\nname: Code Reviewer\ndescription: Reviews code\ncolor: green\n---\nYou review.",
        );
        put(
            ".cursor/agents/helper.md",
            "---\nmodel: fast\n---\n# Helps out\nBody.",
        );
        // At the place Ax writes to, but without the description Ax asks for.
        put(".claude/agents/bare.md", "---\nname: bare\n---\nBare body.");

        let listed = list_agents(&pool, root).await.unwrap();
        let project_found: Vec<&str> = listed
            .found
            .iter()
            .filter(|f| f.source != crate::agent_discovery::SOURCE_USER)
            .map(|f| f.name.as_str())
            .collect();
        assert_eq!(project_found, ["bare", "code-reviewer", "helper"]);

        let read = |source: &str, path: &str, name: Option<&str>| {
            crate::agent_discovery::read_found_in(root, None, source, path, name).unwrap()
        };
        // A file in the IDE folder under another name moves to its own place.
        let moved = import_found_agent(
            &pool,
            root,
            read("project", ".claude/agents/team/Code_Reviewer.md", None),
            false,
        )
        .await
        .unwrap();
        assert!(moved.created);
        assert_eq!(moved.export.state, "written");
        assert_eq!(
            moved.agent.frontmatter.properties["displayName"],
            "Code Reviewer"
        );
        assert_eq!(moved.agent.frontmatter.properties["color"], "green");
        assert!(!root.join(".claude/agents/team/Code_Reviewer.md").exists());
        assert!(ide_path(root, "code-reviewer").is_file());

        // Another client's file is copied and stays.
        let copied = import_found_agent(
            &pool,
            root,
            read("cursor", ".cursor/agents/helper.md", None),
            false,
        )
        .await
        .unwrap();
        assert_eq!(copied.agent.frontmatter.description, "Helps out");
        assert_eq!(copied.export.state, "written");
        assert!(root.join(".cursor/agents/helper.md").is_file());

        // The file at the agent's own place becomes Ax's and is completed.
        let bare = import_found_agent(
            &pool,
            root,
            read("project", ".claude/agents/bare.md", None),
            false,
        )
        .await
        .unwrap();
        assert_eq!(bare.export.state, "written");
        let written = std::fs::read_to_string(ide_path(root, "bare")).unwrap();
        assert!(
            written.contains("description:") && written.contains("Bare body."),
            "{written}"
        );

        // Nothing is offered a second time.
        let listed = list_agents(&pool, root).await.unwrap();
        assert!(listed
            .found
            .iter()
            .all(|f| f.source == crate::agent_discovery::SOURCE_USER));

        // A taken name is refused, replaced on request, or given another name.
        put(
            ".cursor/agents/helper.md",
            "---\ndescription: Helps more\n---\nNew body.",
        );
        // Imported from this file before, so the listing leaves it out.
        assert!(list_agents(&pool, root)
            .await
            .unwrap()
            .found
            .iter()
            .all(|f| f.name != "helper"));
        let again = || read("cursor", ".cursor/agents/helper.md", None);
        assert_eq!(
            import_found_agent(&pool, root, again(), false)
                .await
                .unwrap_err(),
            "agent already in policy: helper"
        );
        let replaced = import_found_agent(&pool, root, again(), true)
            .await
            .unwrap();
        assert!(!replaced.created);
        assert_eq!(replaced.agent.body, "New body.");
        let renamed = import_found_agent(
            &pool,
            root,
            read("cursor", ".cursor/agents/helper.md", Some("helper-2")),
            false,
        )
        .await
        .unwrap();
        assert!(renamed.created);
        assert_eq!(renamed.agent.frontmatter.name, "helper-2");
    }
}

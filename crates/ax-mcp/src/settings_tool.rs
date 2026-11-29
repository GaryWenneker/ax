//! `ax_settings`: read and change the project settings an admin manages from
//! another machine (docs/specs/remote-admin-settings/SPEC.md).
//!
//! The settings live where the Command Center already keeps them:
//! `.ax/ship.toml` and the project's `ax.json`. A `set` validates every value
//! first and writes nothing when one of them is wrong.

use std::path::Path;

use ax_remote::{AzureDevOpsSection, ShipConfig};
use serde_json::{json, Map, Value};

const MIN_BUDGET: u64 = 1_000;
const MAX_BUDGET: u64 = 64_000;
const DEFAULT_AZDO_TOKEN_ENV: &str = "AZDO_PAT";

const VERBOSE: &str = "ui.verbose_mcp";
const BUDGET: &str = "context.budgetTokens";
const TIMEZONE: &str = "ui.timezone";
const LANGUAGE: &str = "reviews.commentLanguage";
const BRANCH: &str = "ship.target_branch";
const RUNNER: &str = "quality_gate.tests.runner";
const INDEX_MODE: &str = "quality_gate.index_mode";
const PROVIDER: &str = "remote.provider";
const AZDO_ORG: &str = "remote.azure_devops.org";
const AZDO_PROJECT: &str = "remote.azure_devops.project";
const AZDO_REPO: &str = "remote.azure_devops.repo_id";
const AZDO_TOKEN_ENV: &str = "remote.azure_devops.token_env";
const WEB_PORT: &str = "ship.web_port";
const GIT_ROOTS: &str = "ship.git_roots";
const POLICY_SYNC: &str = "policy.sync";
const POLICY_REVIEW: &str = "policy.requireReview";
const POLICY_STORAGE: &str = "policy.storage";
const POLICY_DIR: &str = "policy.agentsDir";

const INDEX_MODES: &[(&str, &str)] = &[
    ("incremental", "Incremental (sync)"),
    ("full", "Full codebase"),
];
const STORAGES: &[(&str, &str)] = &[("files", "Files in the project"), ("database", "Database")];
const PROVIDERS: &[(&str, &str)] = &[("azure_devops", "Azure DevOps"), ("github", "GitHub")];

/// One `set` at a time: each reads both files, changes them and writes them back.
static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Runs `ax_settings` for the project at `root`.
pub fn settings_tool(root: &Path, params: &Value) -> Result<Value, String> {
    settings_with_global(root, params, global_config_json().as_deref())
}

fn global_config_json() -> Option<String> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    std::fs::read_to_string(Path::new(&home).join(".ax").join("config.json")).ok()
}

/// `global` is the raw text of `~/.ax/config.json`; only the review language reads it.
fn settings_with_global(
    root: &Path,
    params: &Value,
    global: Option<&str>,
) -> Result<Value, String> {
    match params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("get")
    {
        "get" => get(root, global),
        "set" => set(root, params, global),
        other => Err(format!("unknown action {other:?}: use get or set")),
    }
}

fn get(root: &Path, global: Option<&str>) -> Result<Value, String> {
    let mut warnings = Vec::new();
    let ship = read_ship(root).unwrap_or_else(|err| {
        warnings.push(err);
        ShipConfig::default()
    });
    let ax_json = read_ax_json(root).unwrap_or_else(|err| {
        warnings.push(err);
        json!({})
    });
    let settings = current(&ship, &ax_json, global);
    let mut out = respond(format!("{} settings", settings.len()), settings);
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    Ok(out)
}

fn set(root: &Path, params: &Value, global: Option<&str>) -> Result<Value, String> {
    let values = match params.get("values") {
        Some(Value::Object(values)) if !values.is_empty() => values,
        Some(Value::Object(_)) | None | Some(Value::Null) => return Err("no settings given".into()),
        Some(_) => return Err("values must be an object of setting key to value".into()),
    };
    let _one_writer = WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // A file that does not parse is never overwritten: saving would drop its content.
    let mut ship = read_ship(root)?;
    let mut ax_json = read_ax_json(root)?;
    let before = current(&ship, &ax_json, global);
    for (key, value) in values {
        apply(key, value, &mut ship, &mut ax_json)?;
    }
    let after = current(&ship, &ax_json, global);
    if before.get(WEB_PORT) != after.get(WEB_PORT) {
        let listening = before
            .get(WEB_PORT)
            .and_then(Value::as_u64)
            .and_then(|port| u16::try_from(port).ok())
            .is_some_and(port_in_use);
        if listening {
            return Err(format!(
                "{WEB_PORT} cannot change while a program listens on the current port; stop that program on the server machine first"
            ));
        }
    }
    let changed: Vec<&str> = SCHEMA
        .iter()
        .map(|def| def.key)
        .filter(|key| before.get(*key) != after.get(*key))
        .collect();
    let ax_text = serde_json::to_string_pretty(&ax_json).map_err(|e| e.to_string())? + "\n";
    // Renaming the rules folder moves it on disk. That can still fail (a
    // folder with the new name exists), so it goes first: when it fails,
    // nothing else is saved.
    if changed.contains(&POLICY_DIR) {
        let name = after.get(POLICY_DIR).and_then(Value::as_str).unwrap_or("");
        ax_policy::set_agents_dir(root, name)
            .map_err(|problem| format!("{POLICY_DIR} {problem}"))?;
    }
    if changed.iter().any(|key| in_ship_toml(key)) {
        ax_remote::save_ship_config(root, &ship)?;
    }
    if changed.iter().any(|key| !in_ship_toml(key)) {
        std::fs::write(root.join("ax.json"), ax_text).map_err(|e| e.to_string())?;
    }
    let text = if changed.is_empty() {
        "No changes".to_string()
    } else {
        format!("Changed: {}", changed.join(", "))
    };
    let mut out = respond(text, after);
    out["changed"] = json!(changed);
    Ok(out)
}

fn respond(text: String, settings: Map<String, Value>) -> Value {
    let embed = ax_memory::embed::embed_status();
    json!({
        "text": text,
        "settings": settings,
        "schema": schema_json(),
        "status": { "embeddings": { "backend": embed.backend, "model": embed.model } },
    })
}

/// Whether a program on this machine accepts connections on `port`. The
/// Command Center refuses a new dashboard port while it runs on the old one.
fn port_in_use(port: u16) -> bool {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_millis(300)).is_ok()
}

fn in_ship_toml(key: &str) -> bool {
    key != BUDGET && key != LANGUAGE && !key.starts_with("policy.")
}

fn ship_path(root: &Path) -> std::path::PathBuf {
    root.join(".ax").join("ship.toml")
}

fn read_ship(root: &Path) -> Result<ShipConfig, String> {
    match std::fs::read_to_string(ship_path(root)) {
        Ok(text) => toml::from_str(&text)
            .map_err(|_| ".ax/ship.toml is not valid; fix it before changing settings".to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ShipConfig::default()),
        Err(e) => Err(format!(".ax/ship.toml: {e}")),
    }
}

fn read_ax_json(root: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(root.join("ax.json")) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() => Ok(value),
            _ => Err("ax.json is not a JSON object; fix it before changing settings".into()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("ax.json: {e}")),
    }
}

fn current(ship: &ShipConfig, ax_json: &Value, global: Option<&str>) -> Map<String, Value> {
    let azdo = ship.remote.azure_devops.as_ref();
    let field = |pick: fn(&AzureDevOpsSection) -> &String, default: &str| {
        json!(azdo.map(pick).map_or(default, String::as_str))
    };
    let project = serde_json::to_string(ax_json).ok();
    // An invalid stored code reads as English, the value preflight falls back to as well.
    let language = ax_core::review_language::resolve_review_language(project.as_deref(), global)
        .map_or("en", |lang| lang.code);
    let mut map = Map::new();
    map.insert(VERBOSE.into(), json!(ship.ui.verbose_mcp));
    map.insert(
        BUDGET.into(),
        ax_json
            .pointer("/context/budgetTokens")
            .filter(|v| v.is_u64())
            .cloned()
            .unwrap_or(Value::Null),
    );
    map.insert(TIMEZONE.into(), json!(ship.ui.timezone));
    map.insert(LANGUAGE.into(), json!(language));
    map.insert(BRANCH.into(), json!(ship.ship.target_branch));
    map.insert(RUNNER.into(), json!(ship.quality_gate.tests.runner));
    map.insert(INDEX_MODE.into(), json!(ship.quality_gate.index_mode));
    // A config that never named a provider holds an empty string; the loader's default applies.
    let provider = match ship.remote.provider.as_str() {
        "" => "azure_devops",
        named => named,
    };
    map.insert(PROVIDER.into(), json!(provider));
    map.insert(AZDO_ORG.into(), field(|s| &s.org, ""));
    map.insert(AZDO_PROJECT.into(), field(|s| &s.project, ""));
    map.insert(AZDO_REPO.into(), field(|s| &s.repo_id, ""));
    map.insert(
        AZDO_TOKEN_ENV.into(),
        field(|s| &s.token_env, DEFAULT_AZDO_TOKEN_ENV),
    );
    map.insert(WEB_PORT.into(), json!(ship.ship.web_port));
    map.insert(GIT_ROOTS.into(), json!(ship.ship.git_roots.join("\n")));
    // The policy engine reads these from the project's ax.json, then from the
    // global config; the same order applies here.
    let global_policy = global
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|config| config.get("policy").cloned());
    let layers = [ax_json.get("policy"), global_policy.as_ref()];
    let review = layers
        .iter()
        .find_map(|layer| {
            layer
                .and_then(|p| p.get("requireReview"))
                .and_then(Value::as_bool)
        })
        .unwrap_or(false);
    let storage = layers
        .iter()
        .find_map(|layer| {
            layer
                .and_then(|p| p.get("storage"))
                .and_then(Value::as_str)
                .and_then(ax_policy::PolicyStorage::parse)
        })
        .unwrap_or(ax_policy::PolicyStorage::Files);
    let agents_dir = ax_json
        .pointer("/policy/agentsDir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .and_then(|name| ax_policy::validate_agents_dir_name(name).ok())
        .unwrap_or_else(|| ".agents".to_string());
    map.insert(
        POLICY_SYNC.into(),
        json!(ax_json
            .get("policySync")
            .and_then(Value::as_bool)
            .unwrap_or(false)),
    );
    map.insert(POLICY_REVIEW.into(), json!(review));
    map.insert(POLICY_STORAGE.into(), json!(storage.as_str()));
    map.insert(POLICY_DIR.into(), json!(agents_dir));
    map
}

fn apply(
    key: &str,
    value: &Value,
    ship: &mut ShipConfig,
    ax_json: &mut Value,
) -> Result<(), String> {
    match key {
        VERBOSE => ship.ui.verbose_mcp = boolean(key, value)?,
        BUDGET => set_budget(key, value, ax_json)?,
        TIMEZONE => ship.ui.timezone = timezone(key, value)?,
        LANGUAGE => {
            let code = one_of(key, value, ax_core::review_language::REVIEW_LANGUAGES)?;
            object_at(ax_json, "reviews")?.insert("commentLanguage".into(), json!(code));
        }
        BRANCH => ship.ship.target_branch = branch(key, value)?,
        RUNNER => ship.quality_gate.tests.runner = line(key, value, false)?,
        INDEX_MODE => ship.quality_gate.index_mode = one_of(key, value, INDEX_MODES)?,
        PROVIDER => ship.remote.provider = one_of(key, value, PROVIDERS)?,
        AZDO_ORG => azdo(ship).org = line(key, value, true)?,
        AZDO_PROJECT => azdo(ship).project = line(key, value, true)?,
        AZDO_REPO => azdo(ship).repo_id = line(key, value, true)?,
        AZDO_TOKEN_ENV => azdo(ship).token_env = env_name(key, value)?,
        WEB_PORT => ship.ship.web_port = port(key, value)?,
        GIT_ROOTS => return Err(format!("{key} is read-only")),
        POLICY_DIR => {
            // The policy engine's own rule: one folder name, never `.ax` or `.git`.
            let name = ax_policy::validate_agents_dir_name(text(key, value)?)
                .map_err(|problem| format!("{key} {problem}"))?;
            object_at(ax_json, "policy")?.insert("agentsDir".into(), json!(name));
        }
        POLICY_SYNC => {
            let on = boolean(key, value)?;
            ax_json
                .as_object_mut()
                .ok_or_else(|| "ax.json is not a JSON object".to_string())?
                .insert("policySync".into(), json!(on));
        }
        POLICY_REVIEW => {
            let on = boolean(key, value)?;
            object_at(ax_json, "policy")?.insert("requireReview".into(), json!(on));
        }
        POLICY_STORAGE => {
            let mode = one_of(key, value, STORAGES)?;
            object_at(ax_json, "policy")?.insert("storage".into(), json!(mode));
        }
        other => return Err(format!("unknown setting {other:?}")),
    }
    Ok(())
}

fn azdo(ship: &mut ShipConfig) -> &mut AzureDevOpsSection {
    ship.remote
        .azure_devops
        .get_or_insert_with(|| AzureDevOpsSection {
            org: String::new(),
            project: String::new(),
            repo_id: String::new(),
            token_env: DEFAULT_AZDO_TOKEN_ENV.into(),
        })
}

fn object_at<'a>(ax_json: &'a mut Value, name: &str) -> Result<&'a mut Map<String, Value>, String> {
    ax_json
        .as_object_mut()
        .ok_or_else(|| "ax.json is not a JSON object".to_string())?
        .entry(name)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("ax.json {name} is not a JSON object"))
}

fn set_budget(key: &str, value: &Value, ax_json: &mut Value) -> Result<(), String> {
    if value.is_null() {
        if let Some(context) = ax_json.get_mut("context").and_then(Value::as_object_mut) {
            context.remove("budgetTokens");
        }
        return Ok(());
    }
    let tokens = value
        .as_u64()
        .filter(|tokens| (MIN_BUDGET..=MAX_BUDGET).contains(tokens))
        .ok_or_else(|| {
            format!("{key} must be a whole number from {MIN_BUDGET} to {MAX_BUDGET}, or null for the default")
        })?;
    object_at(ax_json, "context")?.insert("budgetTokens".into(), json!(tokens));
    Ok(())
}

fn port(key: &str, value: &Value) -> Result<u16, String> {
    value
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port >= 1)
        .ok_or_else(|| format!("{key} must be a whole number from 1 to 65535"))
}

fn boolean(key: &str, value: &Value) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("{key} must be true or false"))
}

fn text<'a>(key: &str, value: &'a Value) -> Result<&'a str, String> {
    value
        .as_str()
        .map(str::trim)
        .ok_or_else(|| format!("{key} must be text"))
}

/// One line of text of at most 200 characters.
fn line(key: &str, value: &Value, may_be_empty: bool) -> Result<String, String> {
    let text = text(key, value)?;
    if text.is_empty() && !may_be_empty {
        return Err(format!("{key} must not be empty"));
    }
    if text.chars().count() > 200 || text.chars().any(char::is_control) {
        return Err(format!("{key} must be one line of at most 200 characters"));
    }
    Ok(text.to_string())
}

fn branch(key: &str, value: &Value) -> Result<String, String> {
    let name = line(key, value, false)?;
    let bad = name.starts_with('-')
        || name.contains("..")
        || name
            .chars()
            .any(|c| c.is_whitespace() || "~^:?*[\\".contains(c));
    if bad {
        return Err(format!("{key} must be a git branch name"));
    }
    Ok(name)
}

fn one_of(key: &str, value: &Value, options: &[(&str, &str)]) -> Result<String, String> {
    let chosen = value.as_str().unwrap_or("");
    if options.iter().any(|(code, _)| *code == chosen) {
        return Ok(chosen.to_string());
    }
    let allowed = options
        .iter()
        .map(|(code, _)| *code)
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!("{key} must be one of: {allowed}"))
}

/// Empty means the viewer's own zone. Otherwise the IANA shape `Area/Location`,
/// or `UTC`. The name is checked by shape; this crate carries no zone database.
fn timezone(key: &str, value: &Value) -> Result<String, String> {
    let zone = text(key, value)?;
    let part = |part: &str| {
        !part.is_empty()
            && part.len() <= 32
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_+-".contains(c))
    };
    let parts: Vec<&str> = zone.split('/').collect();
    let shaped = (2..=3).contains(&parts.len())
        && parts.iter().all(|p| part(p))
        && parts[0].chars().all(|c| c.is_ascii_alphabetic());
    if zone.is_empty() || zone == "UTC" || shaped {
        Ok(zone.to_string())
    } else {
        Err(format!(
            "{key} must be an IANA timezone such as Europe/Amsterdam, UTC, or empty for local time"
        ))
    }
}

/// The name of an environment variable. The variable itself is never read here.
fn env_name(key: &str, value: &Value) -> Result<String, String> {
    let name = text(key, value)?;
    let mut chars = name.chars();
    let first = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if first && name.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Ok(name.to_string())
    } else {
        Err(format!(
            "{key} must be the name of an environment variable, not its value"
        ))
    }
}

struct Def {
    key: &'static str,
    group: &'static str,
    label: &'static str,
    description: &'static str,
    kind: &'static str,
    default: fn() -> Value,
    options: &'static [(&'static str, &'static str)],
}

const NO_OPTIONS: &[(&str, &str)] = &[];

const SCHEMA: &[Def] = &[
    Def { key: VERBOSE, group: "agent", label: "MCP output", description: "Write inbound, outbound and enrichment traces of every MCP call to the agent's output panel.", kind: "boolean", default: || json!(true), options: NO_OPTIONS },
    Def { key: BUDGET, group: "agent", label: "Context budget", description: "Most tokens one Ax answer may put in the agent's context. Off uses the built-in default.", kind: "integer", default: || Value::Null, options: NO_OPTIONS },
    Def { key: TIMEZONE, group: "agent", label: "Timezone", description: "Zone for log timestamps. Empty shows each viewer their own local time.", kind: "timezone", default: || json!(""), options: NO_OPTIONS },
    Def { key: LANGUAGE, group: "reviews", label: "Review comment language", description: "Language of the comments an agent posts on a pull request.", kind: "enum", default: || json!("en"), options: ax_core::review_language::REVIEW_LANGUAGES },
    Def { key: BRANCH, group: "ship", label: "Target branch", description: "Base branch for ship comparisons.", kind: "string", default: || json!("main"), options: NO_OPTIONS },
    Def { key: RUNNER, group: "ship", label: "Test runner", description: "Command executed during the tests quality step.", kind: "string", default: || json!("cargo test"), options: NO_OPTIONS },
    Def { key: INDEX_MODE, group: "ship", label: "Index scope", description: "Incremental syncs changed files; full re-indexes the entire codebase.", kind: "enum", default: || json!("incremental"), options: INDEX_MODES },
    Def { key: PROVIDER, group: "provider", label: "PR provider", description: "Where ship opens and updates pull requests.", kind: "enum", default: || json!("azure_devops"), options: PROVIDERS },
    Def { key: AZDO_ORG, group: "provider", label: "Organization", description: "Azure DevOps organization slug.", kind: "string", default: || json!(""), options: NO_OPTIONS },
    Def { key: AZDO_PROJECT, group: "provider", label: "Project", description: "Azure DevOps project name.", kind: "string", default: || json!(""), options: NO_OPTIONS },
    Def { key: AZDO_REPO, group: "provider", label: "Repository ID", description: "UUID of the Azure DevOps repository.", kind: "string", default: || json!(""), options: NO_OPTIONS },
    Def { key: AZDO_TOKEN_ENV, group: "provider", label: "Token variable", description: "Name of the environment variable on the server that holds the Azure DevOps token. The token itself is never shown or stored here.", kind: "envName", default: || json!(DEFAULT_AZDO_TOKEN_ENV), options: NO_OPTIONS },
    Def { key: WEB_PORT, group: "ship", label: "Dashboard port", description: "Local port for the ship dashboard on the server machine. A headless Ax has no dashboard and only keeps the number. It cannot change while a program listens on the current port.", kind: "integer", default: || json!(7070), options: NO_OPTIONS },
    Def { key: GIT_ROOTS, group: "ship", label: "Git repositories", description: "Folders with a git repository that were found in this project, one per line. Ship compares each of them.", kind: "text", default: || json!(""), options: NO_OPTIONS },
    Def { key: POLICY_SYNC, group: "policy", label: "Policy sync", description: "Keep rules and skills in step between this project and its policy roots. Hooks pick a change up at the next sync.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: POLICY_REVIEW, group: "policy", label: "Review required", description: "A new or changed rule or skill waits for approval before agents receive it.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: POLICY_STORAGE, group: "policy", label: "Default storage", description: "Where a new rule or skill is kept. Existing ones stay where they are.", kind: "enum", default: || json!("files"), options: STORAGES },
    Def { key: POLICY_DIR, group: "policy", label: "Rules folder", description: "Name of the folder with rules and skills in the project. Saving another name moves that folder on the server machine.", kind: "string", default: || json!(".agents"), options: NO_OPTIONS },
];

fn schema_json() -> Value {
    SCHEMA
        .iter()
        .map(|def| {
            let mut entry = json!({
                "key": def.key,
                "group": def.group,
                "label": def.label,
                "description": def.description,
                "type": def.kind,
                "default": (def.default)(),
            });
            if !def.options.is_empty() {
                entry["options"] = def
                    .options
                    .iter()
                    .map(|(value, label)| json!({ "value": value, "label": label }))
                    .collect();
            }
            if def.key == BUDGET {
                entry["min"] = json!(MIN_BUDGET);
                entry["max"] = json!(MAX_BUDGET);
                entry["nullable"] = json!(true);
            }
            if def.key == WEB_PORT {
                entry["min"] = json!(1);
                entry["max"] = json!(65535);
            }
            if def.key == GIT_ROOTS {
                entry["readOnly"] = json!(true);
            }
            if def.key.starts_with("remote.azure_devops.") {
                entry["when"] = json!({ "key": PROVIDER, "equals": "azure_devops" });
            }
            entry
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(root: &Path, params: Value) -> Result<Value, String> {
        settings_with_global(root, &params, None)
    }

    fn set_one(root: &Path, key: &str, value: Value) -> Result<Value, String> {
        run(root, json!({ "action": "set", "values": { key: value } }))
    }

    fn ship_text(root: &Path) -> Option<String> {
        std::fs::read_to_string(ship_path(root)).ok()
    }

    // Behavior 1
    #[test]
    fn get_returns_every_setting_with_its_default_and_schema() {
        let dir = tempfile::tempdir().unwrap();
        for params in [json!({}), json!({ "action": "get" })] {
            let out = run(dir.path(), params).unwrap();
            let schema = out["schema"].as_array().unwrap();
            assert_eq!(schema.len(), 18);
            for def in schema {
                let key = def["key"].as_str().unwrap();
                assert_eq!(out["settings"][key], def["default"], "{key}");
                for field in ["group", "label", "description", "type"] {
                    assert!(
                        def[field].as_str().is_some_and(|s| !s.is_empty()),
                        "{key}.{field}"
                    );
                }
            }
            assert_eq!(out["settings"].as_object().unwrap().len(), 18);
            assert_eq!(out["settings"][WEB_PORT], json!(7070));
            assert_eq!(out["settings"][GIT_ROOTS], json!(""));
            assert_eq!(out["settings"][VERBOSE], json!(true));
            assert_eq!(out["settings"][BUDGET], Value::Null);
            assert_eq!(out["settings"][LANGUAGE], json!("en"));
            assert_eq!(out["settings"][BRANCH], json!("main"));
            assert_eq!(out["settings"][AZDO_TOKEN_ENV], json!("AZDO_PAT"));
            assert_eq!(
                out["status"]["embeddings"]["model"],
                json!(ax_memory::embed::ACTIVE_MODEL)
            );
            assert!(out.get("changed").is_none());
            assert!(out.get("warnings").is_none());
        }
        assert!(ship_text(dir.path()).is_none(), "get must not create files");
        assert!(!dir.path().join("ax.json").exists());
    }

    #[test]
    fn schema_lists_options_bounds_and_provider_condition() {
        let schema = schema_json();
        let def = |key: &str| {
            schema
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["key"] == key)
                .unwrap()
                .clone()
        };
        assert_eq!(
            def(INDEX_MODE)["options"],
            json!([{"value":"incremental","label":"Incremental (sync)"},{"value":"full","label":"Full codebase"}])
        );
        assert_eq!(def(LANGUAGE)["options"].as_array().unwrap().len(), 11);
        assert_eq!(def(BUDGET)["min"], json!(1000));
        assert_eq!(def(BUDGET)["max"], json!(64000));
        assert_eq!(def(BUDGET)["nullable"], json!(true));
        assert_eq!(
            def(AZDO_ORG)["when"],
            json!({"key":"remote.provider","equals":"azure_devops"})
        );
        assert!(def(PROVIDER).get("when").is_none());
        assert!(def(VERBOSE).get("options").is_none());
    }

    // Behavior 2
    #[test]
    fn set_writes_only_the_named_key_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let mut seeded = ShipConfig::default();
        seeded.ship.target_branch = "develop".into();
        seeded.ship.web_port = 9191;
        seeded.auto_commit.enabled = true;
        seeded
            .reviewers
            .insert("alice".into(), "a@example.test".into());
        ax_remote::save_ship_config(dir.path(), &seeded).unwrap();

        let out = set_one(dir.path(), VERBOSE, json!(false)).unwrap();
        assert_eq!(out["changed"], json!([VERBOSE]));
        assert_eq!(out["text"], json!("Changed: ui.verbose_mcp"));
        assert_eq!(out["settings"][VERBOSE], json!(false));
        assert_eq!(out["settings"][BRANCH], json!("develop"));
        assert!(out["schema"].is_array());

        let stored = ax_remote::load_ship_config(dir.path());
        assert!(!stored.ui.verbose_mcp);
        assert_eq!(stored.ship.target_branch, "develop");
        assert_eq!(stored.ship.web_port, 9191);
        assert!(stored.auto_commit.enabled);
        assert_eq!(stored.reviewers["alice"], "a@example.test");
        assert!(
            !dir.path().join("ax.json").exists(),
            "a ship setting must not touch ax.json"
        );
    }

    #[test]
    fn set_to_the_current_value_changes_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let out = set_one(dir.path(), BRANCH, json!("main")).unwrap();
        assert_eq!(out["changed"], json!([]));
        assert_eq!(out["text"], json!("No changes"));
        assert!(ship_text(dir.path()).is_none());
        assert!(!dir.path().join("ax.json").exists());
    }

    #[test]
    fn every_ship_setting_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let values = json!({
            VERBOSE: false, TIMEZONE: "Europe/Amsterdam", BRANCH: "release/2.x",
            RUNNER: "npm test", INDEX_MODE: "full", PROVIDER: "github",
            AZDO_ORG: "contoso", AZDO_PROJECT: "Ax Team", AZDO_REPO: "0000-1111", AZDO_TOKEN_ENV: "MY_PAT",
        });
        let out = run(
            dir.path(),
            json!({ "action": "set", "values": values.clone() }),
        )
        .unwrap();
        assert_eq!(out["changed"].as_array().unwrap().len(), 10);
        let read = run(dir.path(), json!({})).unwrap();
        for (key, value) in values.as_object().unwrap() {
            assert_eq!(&read["settings"][key], value, "{key}");
        }
        let stored = ax_remote::load_ship_config(dir.path());
        assert_eq!(stored.quality_gate.tests.runner, "npm test");
        assert_eq!(stored.remote.azure_devops.unwrap().project, "Ax Team");
    }

    // Behavior 3
    #[test]
    fn unknown_key_fails_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let err = run(
            dir.path(),
            json!({ "action": "set", "values": { VERBOSE: false, "ui.nope": 1 } }),
        )
        .unwrap_err();
        assert_eq!(err, "unknown setting \"ui.nope\"");
        assert!(ship_text(dir.path()).is_none());
    }

    // Behavior 4
    #[test]
    fn invalid_values_name_the_key_and_write_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let bad: &[(&str, Value)] = &[
            (VERBOSE, json!("yes")),
            (VERBOSE, json!(1)),
            (BUDGET, json!(-1)),
            (BUDGET, json!(999)),
            (BUDGET, json!(64001)),
            (BUDGET, json!(8000.5)),
            (BUDGET, json!("8000")),
            (TIMEZONE, json!("Not A Zone")),
            (TIMEZONE, json!("Europe")),
            (TIMEZONE, json!("Europe/")),
            (TIMEZONE, json!("9x/Amsterdam")),
            (TIMEZONE, json!("a/b/c/d")),
            (TIMEZONE, json!(3)),
            (LANGUAGE, json!("xx")),
            (LANGUAGE, json!(null)),
            (BRANCH, json!("")),
            (BRANCH, json!("  ")),
            (BRANCH, json!("my branch")),
            (BRANCH, json!("-rf")),
            (BRANCH, json!("a..b")),
            (BRANCH, json!("a:b")),
            (BRANCH, json!(7)),
            (RUNNER, json!("")),
            (RUNNER, json!("a\nb")),
            (RUNNER, json!("x".repeat(201))),
            (INDEX_MODE, json!("sometimes")),
            (PROVIDER, json!("gitlab")),
            (AZDO_ORG, json!(false)),
            (AZDO_TOKEN_ENV, json!("")),
            (AZDO_TOKEN_ENV, json!("my pat")),
            (AZDO_TOKEN_ENV, json!("1PAT")),
            (AZDO_TOKEN_ENV, json!("A=B")),
            (AZDO_TOKEN_ENV, json!("x".repeat(65))),
        ];
        for (key, value) in bad {
            let err = set_one(dir.path(), key, value.clone()).unwrap_err();
            assert!(err.starts_with(key), "{key}={value}: {err}");
        }
        // All or nothing: the valid key next to an invalid one is not written either.
        let err = run(dir.path(), json!({ "action": "set", "values": { BRANCH: "develop", LANGUAGE: "nl", INDEX_MODE: "sometimes" } })).unwrap_err();
        assert_eq!(
            err,
            "quality_gate.index_mode must be one of: incremental, full"
        );
        assert!(ship_text(dir.path()).is_none());
        assert!(!dir.path().join("ax.json").exists());
    }

    #[test]
    fn boundary_values_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        for (key, value) in [
            (BUDGET, json!(1000)),
            (BUDGET, json!(64000)),
            (TIMEZONE, json!("UTC")),
            (TIMEZONE, json!("America/Argentina/Buenos_Aires")),
            (TIMEZONE, json!("Etc/GMT+5")),
            (TIMEZONE, json!("")),
            (RUNNER, json!("x".repeat(200))),
            (AZDO_TOKEN_ENV, json!("_X9")),
            (AZDO_TOKEN_ENV, json!("x".repeat(64))),
            (AZDO_ORG, json!("")),
            (BRANCH, json!("feature/a-b_c.1")),
        ] {
            let out = set_one(dir.path(), key, value.clone()).unwrap();
            assert_eq!(out["settings"][key], value, "{key}");
        }
        assert_eq!(
            set_one(dir.path(), BRANCH, json!("  develop  ")).unwrap()["settings"][BRANCH],
            json!("develop")
        );
    }

    // Behavior 5
    #[test]
    fn set_without_values_fails() {
        let dir = tempfile::tempdir().unwrap();
        for params in [
            json!({"action":"set"}),
            json!({"action":"set","values":{}}),
            json!({"action":"set","values":null}),
        ] {
            assert_eq!(run(dir.path(), params).unwrap_err(), "no settings given");
        }
        assert_eq!(
            run(dir.path(), json!({"action":"set","values":[1]})).unwrap_err(),
            "values must be an object of setting key to value"
        );
    }

    // Behavior 6
    #[test]
    fn unknown_action_fails() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            run(dir.path(), json!({"action":"reset"})).unwrap_err(),
            "unknown action \"reset\": use get or set"
        );
    }

    // Behavior 7
    #[test]
    fn token_setting_holds_the_variable_name_and_never_its_value() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("AX_SETTINGS_TEST_PAT", "s3cr3t-token-value");
        let out = set_one(dir.path(), AZDO_TOKEN_ENV, json!("AX_SETTINGS_TEST_PAT")).unwrap();
        assert_eq!(
            out["settings"][AZDO_TOKEN_ENV],
            json!("AX_SETTINGS_TEST_PAT")
        );
        let read = run(dir.path(), json!({})).unwrap();
        for text in [
            out.to_string(),
            read.to_string(),
            ship_text(dir.path()).unwrap(),
        ] {
            assert!(!text.contains("s3cr3t-token-value"));
        }
    }

    // Behavior 8
    #[test]
    fn review_language_is_the_one_preflight_reports() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"name":"keep","reviews":{"other":1}}"#,
        )
        .unwrap();
        let out = set_one(dir.path(), LANGUAGE, json!("nl")).unwrap();
        assert_eq!(out["changed"], json!([LANGUAGE]));
        let text = std::fs::read_to_string(dir.path().join("ax.json")).unwrap();
        let line = ax_core::review_language::resolve_review_language(Some(&text), None)
            .map(ax_core::review_language::review_language_line)
            .unwrap();
        assert_eq!(
            line,
            "PR review comments: Nederlands (reviews.commentLanguage=nl)"
        );
        let stored: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(stored["name"], json!("keep"));
        assert_eq!(stored["reviews"]["other"], json!(1));
        assert!(
            ship_text(dir.path()).is_none(),
            "an ax.json setting must not touch ship.toml"
        );
    }

    #[test]
    fn review_language_falls_back_to_the_global_config() {
        let dir = tempfile::tempdir().unwrap();
        let global = r#"{"reviews":{"commentLanguage":"de"}}"#;
        let out = settings_with_global(dir.path(), &json!({}), Some(global)).unwrap();
        assert_eq!(out["settings"][LANGUAGE], json!("de"));
    }

    #[test]
    fn context_budget_is_stored_where_the_engine_reads_it_and_null_clears_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"context":{"memoryTokens":500}}"#,
        )
        .unwrap();
        let out = set_one(dir.path(), BUDGET, json!(8000)).unwrap();
        assert_eq!(out["settings"][BUDGET], json!(8000));
        let stored: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("ax.json")).unwrap())
                .unwrap();
        assert_eq!(
            stored["context"],
            json!({"memoryTokens":500,"budgetTokens":8000})
        );

        let out = set_one(dir.path(), BUDGET, Value::Null).unwrap();
        assert_eq!(out["changed"], json!([BUDGET]));
        assert_eq!(out["settings"][BUDGET], Value::Null);
        let stored: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("ax.json")).unwrap())
                .unwrap();
        assert_eq!(stored["context"], json!({"memoryTokens":500}));
    }

    #[test]
    fn a_broken_config_file_is_reported_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(ship_path(dir.path()), "[ship\nbroken").unwrap();
        let err = set_one(dir.path(), LANGUAGE, json!("nl")).unwrap_err();
        assert_eq!(
            err,
            ".ax/ship.toml is not valid; fix it before changing settings"
        );
        assert_eq!(ship_text(dir.path()).unwrap(), "[ship\nbroken");
        assert!(!dir.path().join("ax.json").exists());
        let out = run(dir.path(), json!({})).unwrap();
        assert_eq!(
            out["warnings"],
            json!([".ax/ship.toml is not valid; fix it before changing settings"])
        );
        assert_eq!(out["settings"][BRANCH], json!("main"));

        let dir = tempfile::tempdir().unwrap();
        for broken in ["{nope", "[1,2]"] {
            std::fs::write(dir.path().join("ax.json"), broken).unwrap();
            let err = set_one(dir.path(), VERBOSE, json!(false)).unwrap_err();
            assert_eq!(
                err,
                "ax.json is not a JSON object; fix it before changing settings"
            );
            assert_eq!(
                std::fs::read_to_string(dir.path().join("ax.json")).unwrap(),
                broken
            );
            assert!(ship_text(dir.path()).is_none());
            assert_eq!(
                run(dir.path(), json!({})).unwrap()["warnings"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
        }
    }

    #[test]
    fn a_nested_value_of_the_wrong_shape_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ax.json"), r#"{"reviews":3,"context":"x"}"#).unwrap();
        assert_eq!(
            set_one(dir.path(), LANGUAGE, json!("nl")).unwrap_err(),
            "ax.json reviews is not a JSON object"
        );
        assert_eq!(
            set_one(dir.path(), BUDGET, json!(2000)).unwrap_err(),
            "ax.json context is not a JSON object"
        );
    }
    /// A port nothing listens on: bound once, then released.
    fn free_port() -> u16 {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap().port()
    }

    fn with_port(port: u16) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(
            ship_path(dir.path()),
            format!("[ship]\nweb_port = {port}\n"),
        )
        .unwrap();
        dir
    }

    // Slice D, D2
    #[test]
    fn the_dashboard_port_is_saved_when_nothing_listens_on_the_current_one() {
        let dir = with_port(free_port());
        let next = free_port();
        let out = set_one(dir.path(), WEB_PORT, json!(next)).unwrap();
        assert_eq!(out["settings"][WEB_PORT], json!(next));
        assert_eq!(out["changed"], json!([WEB_PORT]));
        assert!(ship_text(dir.path())
            .unwrap()
            .contains(&format!("web_port = {next}")));
        for edge in [1u16, 65535] {
            assert_eq!(
                set_one(dir.path(), WEB_PORT, json!(edge)).unwrap()["settings"][WEB_PORT],
                json!(edge)
            );
        }
    }

    #[test]
    fn the_dashboard_port_is_not_changed_under_a_running_command_center() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let current = listener.local_addr().unwrap().port();
        let dir = with_port(current);
        let before = ship_text(dir.path());
        let err = set_one(dir.path(), WEB_PORT, json!(free_port())).unwrap_err();
        assert_eq!(
            err,
            "ship.web_port cannot change while a program listens on the current port; stop that program on the server machine first"
        );
        assert_eq!(ship_text(dir.path()), before);
        // Saving the same port, or another setting, is not a change of the port.
        assert_eq!(
            set_one(dir.path(), WEB_PORT, json!(current)).unwrap()["changed"],
            json!([])
        );
        assert_eq!(
            set_one(dir.path(), VERBOSE, json!(false)).unwrap()["changed"],
            json!([VERBOSE])
        );
        drop(listener);
        set_one(dir.path(), WEB_PORT, json!(free_port())).unwrap();
    }

    #[test]
    fn a_bad_dashboard_port_names_the_key_and_writes_nothing() {
        let dir = with_port(free_port());
        let before = ship_text(dir.path());
        for bad in [
            json!(0),
            json!(65536),
            json!(-1),
            json!(7070.5),
            json!("7070"),
            Value::Null,
            json!(true),
        ] {
            assert_eq!(
                set_one(dir.path(), WEB_PORT, bad.clone()).unwrap_err(),
                "ship.web_port must be a whole number from 1 to 65535",
                "{bad}"
            );
        }
        assert_eq!(ship_text(dir.path()), before);
    }

    #[test]
    fn the_git_repositories_are_shown_one_per_line_and_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(
            ship_path(dir.path()),
            "[ship]\ngit_roots = [\"api\", \"web ui\"]\n",
        )
        .unwrap();
        let before = ship_text(dir.path());
        let out = run(dir.path(), json!({})).unwrap();
        assert_eq!(out["settings"][GIT_ROOTS], json!("api\nweb ui"));
        for value in [json!("other"), json!(""), json!(["api"]), Value::Null] {
            assert_eq!(
                set_one(dir.path(), GIT_ROOTS, value).unwrap_err(),
                "ship.git_roots is read-only"
            );
        }
        // Also when a valid change comes with it: nothing is saved.
        let err = run(
            dir.path(),
            json!({ "action": "set", "values": { VERBOSE: false, GIT_ROOTS: "x" } }),
        )
        .unwrap_err();
        assert_eq!(err, "ship.git_roots is read-only");
        assert_eq!(ship_text(dir.path()), before);
    }

    #[test]
    fn the_schema_describes_the_command_center_rows() {
        let schema = schema_json();
        let def = |key: &str| {
            schema
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["key"] == key)
                .unwrap()
                .clone()
        };
        let port = def(WEB_PORT);
        assert_eq!(port["group"], "ship");
        assert_eq!(port["type"], "integer");
        assert_eq!(
            (port["min"].clone(), port["max"].clone()),
            (json!(1), json!(65535))
        );
        assert!(port.get("nullable").is_none());
        let roots = def(GIT_ROOTS);
        assert_eq!(roots["group"], "ship");
        assert_eq!(roots["type"], "text");
        assert_eq!(roots["readOnly"], json!(true));
        assert_eq!(def(POLICY_SYNC).get("readOnly"), None);
    }
    // Slice E, E1
    fn ax_json(root: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(root.join("ax.json")).unwrap()).unwrap()
    }

    #[test]
    fn policy_settings_default_to_what_the_policy_engine_reads() {
        let dir = tempfile::tempdir().unwrap();
        let out = run(dir.path(), json!({})).unwrap();
        assert_eq!(out["settings"][POLICY_SYNC], json!(false));
        assert_eq!(out["settings"][POLICY_REVIEW], json!(false));
        assert_eq!(out["settings"][POLICY_STORAGE], json!("files"));
        assert_eq!(out["settings"][POLICY_DIR], json!(".agents"));
        assert_eq!(
            out["settings"][POLICY_SYNC],
            json!(ax_policy::policy_sync_enabled(dir.path()))
        );
        assert_eq!(
            out["settings"][POLICY_DIR],
            json!(ax_policy::agents_dir_name(dir.path()))
        );
    }

    #[test]
    fn policy_settings_are_saved_where_the_policy_engine_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"name":"demo","policy":{"stacks":["rust"]}}"#,
        )
        .unwrap();
        let out = run(
            dir.path(),
            json!({ "action": "set", "values": { POLICY_SYNC: true, POLICY_REVIEW: true, POLICY_STORAGE: "database" } }),
        )
        .unwrap();
        assert_eq!(
            out["changed"],
            json!([POLICY_SYNC, POLICY_REVIEW, POLICY_STORAGE])
        );
        assert_eq!(
            ax_json(dir.path()),
            json!({"name":"demo","policySync":true,"policy":{"stacks":["rust"],"requireReview":true,"storage":"database"}})
        );
        assert!(ax_policy::policy_sync_enabled(dir.path()));
        assert!(ship_text(dir.path()).is_none(), "no ship setting changed");
        // One at a time, and back again.
        assert_eq!(
            set_one(dir.path(), POLICY_SYNC, json!(false)).unwrap()["changed"],
            json!([POLICY_SYNC])
        );
        assert!(!ax_policy::policy_sync_enabled(dir.path()));
        assert_eq!(
            set_one(dir.path(), POLICY_STORAGE, json!("files")).unwrap()["settings"]
                [POLICY_STORAGE],
            json!("files")
        );
        assert_eq!(
            set_one(dir.path(), POLICY_REVIEW, json!(false)).unwrap()["settings"][POLICY_REVIEW],
            json!(false)
        );
        assert_eq!(ax_json(dir.path())["policy"]["stacks"], json!(["rust"]));
    }

    #[test]
    fn a_bad_policy_value_names_the_key_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for (key, bad, message) in [
            (
                POLICY_STORAGE,
                json!("cloud"),
                "policy.storage must be one of: files, database",
            ),
            (
                POLICY_STORAGE,
                json!(true),
                "policy.storage must be one of: files, database",
            ),
            (
                POLICY_SYNC,
                json!("yes"),
                "policy.sync must be true or false",
            ),
            (
                POLICY_REVIEW,
                json!(1),
                "policy.requireReview must be true or false",
            ),
        ] {
            assert_eq!(set_one(dir.path(), key, bad).unwrap_err(), message);
        }
        // A good value next to a bad one is not saved either.
        let err = run(
            dir.path(),
            json!({ "action": "set", "values": { POLICY_SYNC: true, POLICY_STORAGE: "cloud" } }),
        )
        .unwrap_err();
        assert_eq!(err, "policy.storage must be one of: files, database");
        assert!(!dir.path().join("ax.json").exists());
        std::fs::write(dir.path().join("ax.json"), r#"{"policy":7}"#).unwrap();
        assert_eq!(
            set_one(dir.path(), POLICY_REVIEW, json!(true)).unwrap_err(),
            "ax.json policy is not a JSON object"
        );
    }

    // Slice L, L2: the rules folder is renamed by moving it, under the policy engine's rules.
    fn rules_project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".agents/rules")).unwrap();
        std::fs::write(dir.path().join(".agents/rules/one.mdc"), "# one\n").unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(dir.path().join(".ax/keep"), "x").unwrap();
        dir
    }

    #[test]
    fn renaming_the_rules_folder_moves_it_and_saves_the_name() {
        let dir = rules_project();
        assert_eq!(
            run(dir.path(), json!({})).unwrap()["settings"][POLICY_DIR],
            json!(".agents")
        );
        let out = set_one(dir.path(), POLICY_DIR, json!("team-rules")).unwrap();
        assert_eq!(out["changed"], json!([POLICY_DIR]));
        assert_eq!(out["settings"][POLICY_DIR], json!("team-rules"));
        assert!(
            dir.path().join("team-rules/rules/one.mdc").is_file(),
            "the folder moved with its files"
        );
        assert!(!dir.path().join(".agents").exists());
        assert_eq!(ax_policy::agents_dir_name(dir.path()), "team-rules");
        assert_eq!(
            ax_json(dir.path())["policy"]["agentsDir"],
            json!("team-rules")
        );
        // The same name again changes and moves nothing.
        assert_eq!(
            set_one(dir.path(), POLICY_DIR, json!("team-rules")).unwrap()["changed"],
            json!([])
        );
        // An empty name is the default again, and the folder moves back.
        let out = set_one(dir.path(), POLICY_DIR, json!("  ")).unwrap();
        assert_eq!(out["settings"][POLICY_DIR], json!(".agents"));
        assert!(dir.path().join(".agents/rules/one.mdc").is_file());
        assert!(!dir.path().join("team-rules").exists());
    }

    #[test]
    fn a_refused_rename_moves_and_saves_nothing() {
        let dir = rules_project();
        std::fs::create_dir_all(dir.path().join("taken")).unwrap();
        std::fs::write(dir.path().join("ax.json"), r#"{"name":"demo"}"#).unwrap();
        let before = std::fs::read_to_string(dir.path().join("ax.json")).unwrap();
        for bad in [
            json!(".ax"),
            json!(".git"),
            json!("a/b"),
            json!("..\\up"),
            json!("../up"),
            json!("/abs"),
            json!("C:rules"),
            json!(7),
            Value::Null,
        ] {
            let err = set_one(dir.path(), POLICY_DIR, bad.clone()).unwrap_err();
            assert!(err.starts_with("policy.agentsDir "), "{bad}: {err}");
        }
        // A folder with that name is already there.
        let err = set_one(dir.path(), POLICY_DIR, json!("taken")).unwrap_err();
        assert_eq!(
            err,
            "policy.agentsDir cannot rename policy directory to taken: that folder already exists"
        );
        // A bad value next to a good name: checked before anything moves.
        let err = run(
            dir.path(),
            json!({ "action": "set", "values": { POLICY_DIR: "fine", POLICY_STORAGE: "cloud" } }),
        )
        .unwrap_err();
        assert_eq!(err, "policy.storage must be one of: files, database");
        // A move that fails saves none of the other values either.
        let err = run(dir.path(), json!({ "action": "set", "values": { POLICY_DIR: "taken", POLICY_SYNC: true, VERBOSE: false } })).unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        assert!(
            dir.path().join(".agents/rules/one.mdc").is_file(),
            "the folder stayed"
        );
        assert!(!dir.path().join("fine").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("ax.json")).unwrap(),
            before
        );
        assert!(ship_text(dir.path()).is_none());
        assert!(dir.path().join(".ax/keep").is_file(), ".ax is never moved");
    }

    #[test]
    fn a_rename_is_saved_together_with_the_other_values() {
        let dir = rules_project();
        let out = run(dir.path(), json!({ "action": "set", "values": { POLICY_DIR: "shared", POLICY_REVIEW: true, BRANCH: "develop" } })).unwrap();
        assert_eq!(out["changed"], json!([BRANCH, POLICY_REVIEW, POLICY_DIR]));
        assert!(dir.path().join("shared/rules/one.mdc").is_file());
        assert_eq!(
            ax_json(dir.path())["policy"],
            json!({"agentsDir":"shared","requireReview":true})
        );
        assert!(ship_text(dir.path()).unwrap().contains("develop"));
        // A project without a rules folder just takes the name.
        let empty = tempfile::tempdir().unwrap();
        set_one(empty.path(), POLICY_DIR, json!("later")).unwrap();
        assert_eq!(ax_policy::agents_dir_name(empty.path()), "later");
        assert!(!empty.path().join("later").exists());
    }

    #[test]
    fn policy_storage_and_review_fall_back_to_the_global_config() {
        let dir = tempfile::tempdir().unwrap();
        let global = r#"{"policy":{"storage":"database","requireReview":true}}"#;
        let out = settings_with_global(dir.path(), &json!({}), Some(global)).unwrap();
        assert_eq!(out["settings"][POLICY_STORAGE], json!("database"));
        assert_eq!(out["settings"][POLICY_REVIEW], json!(true));
        // The project's own value wins.
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"policy":{"storage":"files","requireReview":false}}"#,
        )
        .unwrap();
        let out = settings_with_global(dir.path(), &json!({}), Some(global)).unwrap();
        assert_eq!(out["settings"][POLICY_STORAGE], json!("files"));
        assert_eq!(out["settings"][POLICY_REVIEW], json!(false));
        // A global file that is not JSON is ignored.
        let out = settings_with_global(
            tempfile::tempdir().unwrap().path(),
            &json!({}),
            Some("{nope"),
        )
        .unwrap();
        assert_eq!(out["settings"][POLICY_STORAGE], json!("files"));
    }

    #[test]
    fn the_schema_describes_the_policy_rows() {
        let schema = schema_json();
        let def = |key: &str| {
            schema
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["key"] == key)
                .unwrap()
                .clone()
        };
        for key in [POLICY_SYNC, POLICY_REVIEW, POLICY_STORAGE, POLICY_DIR] {
            assert_eq!(def(key)["group"], "policy", "{key}");
        }
        assert_eq!(
            def(POLICY_STORAGE)["options"],
            json!([{"value":"files","label":"Files in the project"},{"value":"database","label":"Database"}])
        );
        assert_eq!(def(POLICY_DIR).get("readOnly"), None);
        assert_eq!(def(POLICY_DIR)["type"], "string");
        assert_eq!(
            schema
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| d.get("readOnly").is_some())
                .count(),
            1
        );
    }
}

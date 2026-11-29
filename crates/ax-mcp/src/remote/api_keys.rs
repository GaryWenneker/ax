//! The API keys of a running remote MCP server, and the `ax_api_keys` tool
//! that changes them: the configuration file first, then the running server.
//!
//! The file is the record. A change reads it, edits only `api_keys`, checks
//! that the result still loads, replaces the file through a temporary file and
//! only then swaps the keys the server checks requests against.
use super::config::{ApiKey, RemoteConfig};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
};

/// More keys than this is a mistake or an attack; every request is compared
/// against each key.
const MAX_KEYS: usize = 200;
const MAX_ID: usize = 64;

#[derive(Clone)]
pub struct ApiKeyStore(Arc<Inner>);

struct Inner {
    keys: RwLock<Arc<Vec<ApiKey>>>,
    /// The configuration file; `None` when the server was not started from one.
    path: Option<PathBuf>,
    /// One change at a time: read, edit, write, swap.
    change: Mutex<()>,
    #[cfg(test)]
    fail_rename: std::sync::atomic::AtomicBool,
}

/// Who calls the tool, as the server authenticated the request.
#[derive(Clone, Debug)]
pub struct Caller {
    /// The project of the connection. Only its keys can be changed.
    pub project: String,
    /// The id of the API key the request was made with, if it was one.
    pub key_id: Option<String>,
    /// Whether the caller itself may write in this project.
    pub write: bool,
    /// Whether the caller itself holds the project's admin grant.
    pub admin: bool,
}

/// One row for the audit log. Never holds a key or a hash.
#[derive(Debug, PartialEq)]
pub struct Audit {
    pub event: &'static str,
    pub key: String,
    pub details: Value,
}

pub fn definition() -> Value {
    json!({
        "name": "ax_api_keys",
        "description": "API keys of this remote MCP server, for the project of the connection. Actions: list (default), create (returns the new key once), set_grants, remove. A change is saved to the server's configuration file and applies at once, without a restart.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["list", "create", "set_grants", "remove"]},
                "id": {"type": "string", "description": "Key id: letters, digits, - and _, at most 64"},
                "write": {"type": "boolean", "description": "The key may change the project"},
                "admin": {"type": "boolean", "description": "The key may use the admin tools. Requires write"}
            }
        }
    })
}

impl ApiKeyStore {
    /// Keys that cannot be saved: the server has no configuration file.
    pub fn fixed(keys: Vec<ApiKey>) -> Self {
        Self::new(keys, None)
    }

    /// Keys loaded from the configuration file at `path`.
    pub fn from_file(keys: Vec<ApiKey>, path: PathBuf) -> Self {
        Self::new(keys, Some(path))
    }

    fn new(keys: Vec<ApiKey>, path: Option<PathBuf>) -> Self {
        Self(Arc::new(Inner {
            keys: RwLock::new(Arc::new(keys)),
            path,
            change: Mutex::new(()),
            #[cfg(test)]
            fail_rename: std::sync::atomic::AtomicBool::new(false),
        }))
    }

    /// The keys requests are checked against right now.
    pub fn current(&self) -> Arc<Vec<ApiKey>> {
        self.0
            .keys
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Runs one `ax_api_keys` action. Rows for the audit log are added to `audit`.
    pub fn tool(
        &self,
        caller: &Caller,
        params: &Value,
        audit: &mut Vec<Audit>,
    ) -> Result<Value, String> {
        let action = match params.get("action") {
            None | Some(Value::Null) => "list",
            Some(Value::String(action)) => action.as_str(),
            Some(_) => return Err("action must be text".into()),
        };
        match action {
            "list" => Ok(self.listing(caller, "API keys")),
            "create" => {
                let id = new_id(params)?;
                let (write, admin) = grants(params, false)?;
                self.refuse(may_grant(caller, write, admin), &id, audit)?;
                let secret = generate();
                let hash = hex::encode(Sha256::digest(secret.as_bytes()));
                let project = caller.project.clone();
                self.change(|keys, entries| {
                    if keys.iter().any(|k| k.id == id) {
                        return Err(format!("An API key with the id \"{id}\" already exists"));
                    }
                    if keys.len() >= MAX_KEYS {
                        return Err(format!("This server holds at most {MAX_KEYS} API keys"));
                    }
                    let mut entry =
                        json!({"id": id, "sha256": hash, "projects": [project], "write": write});
                    if admin {
                        entry["admin"] = json!(true);
                    }
                    entries.push(entry);
                    Ok(())
                })?;
                audit.push(Audit {
                    event: "api_key.created",
                    key: id.clone(),
                    details: json!({"project": caller.project, "write": write, "admin": admin}),
                });
                let mut out = self.listing(caller, "API keys. The new key is shown once");
                out["id"] = json!(id);
                out["key"] = json!(secret);
                Ok(out)
            }
            "set_grants" => {
                let id = known_id(params)?;
                let (write, admin) = grants(params, true)?;
                self.refuse(may_grant(caller, write, admin), &id, audit)?;
                let mut denied = None;
                let result = self.change(|keys, entries| {
                    let key = find(keys, &id)?;
                    if let Err(reason) = may_touch(caller, key) {
                        denied = Some(reason.clone());
                        return Err(reason);
                    }
                    if caller.key_id.as_deref() == Some(id.as_str()) && key.admin && !admin {
                        let reason =
                            "You cannot take the admin grant from the key you are connected with"
                                .to_string();
                        denied = Some(reason.clone());
                        return Err(reason);
                    }
                    let entry = entry_mut(entries, &id)?;
                    entry.insert("write".into(), json!(write));
                    if admin {
                        entry.insert("admin".into(), json!(true));
                    } else {
                        entry.remove("admin");
                    }
                    Ok(())
                });
                self.settle(result, denied, &id, audit)?;
                audit.push(Audit {
                    event: "api_key.grants_changed",
                    key: id,
                    details: json!({"project": caller.project, "write": write, "admin": admin}),
                });
                Ok(self.listing(caller, "API keys"))
            }
            "remove" => {
                let id = known_id(params)?;
                let mut denied = None;
                let result = self.change(|keys, entries| {
                    let key = find(keys, &id)?;
                    if let Err(reason) = may_touch(caller, key) {
                        denied = Some(reason.clone());
                        return Err(reason);
                    }
                    if caller.key_id.as_deref() == Some(id.as_str()) {
                        let reason = "You cannot remove the key you are connected with".to_string();
                        denied = Some(reason.clone());
                        return Err(reason);
                    }
                    let before = entries.len();
                    entries.retain(|e| e.get("id").and_then(Value::as_str) != Some(id.as_str()));
                    if entries.len() + 1 != before {
                        return Err(
                            "The configuration file lists this key id more than once".into()
                        );
                    }
                    Ok(())
                });
                self.settle(result, denied, &id, audit)?;
                audit.push(Audit {
                    event: "api_key.removed",
                    key: id,
                    details: json!({"project": caller.project}),
                });
                Ok(self.listing(caller, "API keys"))
            }
            other => Err(format!(
                "Unknown action \"{}\". Use list, create, set_grants or remove",
                other.chars().take(40).collect::<String>()
            )),
        }
    }

    /// Records a refusal in the audit before passing it on.
    fn refuse(
        &self,
        verdict: Result<(), String>,
        id: &str,
        audit: &mut Vec<Audit>,
    ) -> Result<(), String> {
        verdict.inspect_err(|reason| {
            audit.push(Audit {
                event: "api_key.denied",
                key: id.to_owned(),
                details: json!({"reason": reason}),
            })
        })
    }

    fn settle(
        &self,
        result: Result<(), String>,
        denied: Option<String>,
        id: &str,
        audit: &mut Vec<Audit>,
    ) -> Result<(), String> {
        if let Some(reason) = denied {
            audit.push(Audit {
                event: "api_key.denied",
                key: id.to_owned(),
                details: json!({"reason": reason}),
            });
        }
        result
    }

    /// The keys of the caller's project. Never a hash.
    fn listing(&self, caller: &Caller, noun: &str) -> Value {
        let keys = self.current();
        let rows: Vec<Value> = keys
            .iter()
            .filter(|k| k.projects.contains(&caller.project))
            .map(|k| {
                json!({
                    "id": k.id,
                    "projects": k.projects,
                    "write": k.write,
                    "admin": k.admin,
                    "editable": may_touch(caller, k).is_ok(),
                    "current": caller.key_id.as_deref() == Some(k.id.as_str()),
                })
            })
            .collect();
        json!({
            "text": format!("{} {noun}", rows.len()),
            "keys": rows,
            "project": caller.project,
            "writable": self.0.path.is_some(),
            "can": {"write": caller.write, "admin": caller.admin},
        })
    }

    /// Reads the file, lets `edit` change its `api_keys`, saves it and then
    /// makes the running server use the result. Nothing changes on any error.
    fn change(
        &self,
        edit: impl FnOnce(&[ApiKey], &mut Vec<Value>) -> Result<(), String>,
    ) -> Result<(), String> {
        let path = self.0.path.as_deref().ok_or(
            "This server was not started from a configuration file, so API keys cannot be saved",
        )?;
        let _one = self
            .0
            .change
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("The configuration file cannot be read: {}", e.kind()))?;
        let mut document: Value = serde_json::from_str(&text)
            .map_err(|_| "The configuration file is not valid JSON; fix it on the server first")?;
        let before = load(&document).map_err(|e| {
            format!("The configuration file is not valid ({e}); fix it on the server first")
        })?;
        let root = document
            .as_object_mut()
            .ok_or("The configuration file is not valid JSON; fix it on the server first")?;
        let entries = root
            .entry("api_keys")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or("The configuration file is not valid JSON; fix it on the server first")?;
        edit(&before.api_keys, entries)?;
        let after = load(&document).map_err(|e| format!("The change was refused: {e}"))?;
        let mut text = serde_json::to_string_pretty(&document).map_err(|e| e.to_string())?;
        text.push('\n');
        self.save(path, &text)?;
        *self
            .0
            .keys
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(after.api_keys);
        Ok(())
    }

    /// Temporary file beside the target, then rename: a reader sees the old
    /// file or the new one, never half of either.
    fn save(&self, path: &Path, text: &str) -> Result<(), String> {
        use std::io::Write;
        let failed =
            |e: std::io::Error| format!("The configuration file cannot be saved: {}", e.kind());
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("The configuration file cannot be saved: its name is not valid")?;
        let temporary =
            path.with_file_name(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
        let written = (|| {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            if let Ok(meta) = std::fs::metadata(path) {
                file.set_permissions(meta.permissions())?;
            }
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            #[cfg(test)]
            if self.0.fail_rename.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(std::io::Error::other("stopped before the rename"));
            }
            std::fs::rename(&temporary, path)
        })();
        written.map_err(|e| {
            let _ = std::fs::remove_file(&temporary);
            failed(e)
        })
    }
}

fn load(document: &Value) -> Result<RemoteConfig, String> {
    let mut config: RemoteConfig =
        serde_json::from_value(document.clone()).map_err(|e| e.to_string())?;
    config.validate()?;
    Ok(config)
}

/// 256 random bits. A v4 UUID carries 122, so three are hashed into one value.
fn generate() -> String {
    let mut hasher = Sha256::new();
    for _ in 0..3 {
        hasher.update(uuid::Uuid::new_v4().as_bytes());
    }
    format!("axk_{}", hex::encode(hasher.finalize()))
}

fn text_param<'a>(params: &'a Value, name: &str) -> Result<&'a str, String> {
    match params.get(name) {
        Some(Value::String(text)) => Ok(text),
        Some(Value::Null) | None => Err(format!("{name} is required")),
        Some(_) => Err(format!("{name} must be text")),
    }
}

fn new_id(params: &Value) -> Result<String, String> {
    let id = text_param(params, "id")?;
    if id.is_empty()
        || id.len() > MAX_ID
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(format!("id must be 1 to {MAX_ID} letters, digits, - or _"));
    }
    Ok(id.to_owned())
}

/// An id that should already exist: bounded, so a hostile value is not echoed at length.
fn known_id(params: &Value) -> Result<String, String> {
    let id = text_param(params, "id")?;
    if id.is_empty() || id.len() > 256 {
        return Err("No API key with that id".into());
    }
    Ok(id.to_owned())
}

/// `write` and `admin` from the arguments. On a change both must be given, so
/// a caller never switches one off by leaving it out.
fn grants(params: &Value, required: bool) -> Result<(bool, bool), String> {
    let flag = |name: &str| match params.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        None | Some(Value::Null) if !required => Ok(false),
        None | Some(Value::Null) => Err(format!("{name} is required: true or false")),
        Some(_) => Err(format!("{name} must be true or false")),
    };
    let (write, admin) = (flag("write")?, flag("admin")?);
    if admin && !write {
        return Err("A key with the admin grant must also have write access".into());
    }
    Ok((write, admin))
}

/// Nobody hands out more than they hold themselves.
fn may_grant(caller: &Caller, write: bool, admin: bool) -> Result<(), String> {
    if admin && !caller.admin {
        return Err("Only a caller with the admin grant can give a key the admin grant".into());
    }
    if write && !caller.write {
        return Err("Only a caller with write access can give a key write access".into());
    }
    Ok(())
}

/// A key is changed or removed only from its own, single project, and not by
/// a caller that holds less than the key does.
fn may_touch(caller: &Caller, key: &ApiKey) -> Result<(), String> {
    if key.projects.len() != 1 || key.projects[0] != caller.project {
        return Err(
            "This key also covers other projects; change it in the server's configuration file"
                .into(),
        );
    }
    if (key.admin && !caller.admin) || (key.write && !caller.write) {
        return Err("This key holds a grant you do not have yourself".into());
    }
    Ok(())
}

fn find<'a>(keys: &'a [ApiKey], id: &str) -> Result<&'a ApiKey, String> {
    keys.iter()
        .find(|k| k.id == id)
        .ok_or_else(|| "No API key with that id".to_string())
}

fn entry_mut<'a>(
    entries: &'a mut [Value],
    id: &str,
) -> Result<&'a mut serde_json::Map<String, Value>, String> {
    entries
        .iter_mut()
        .find(|e| e.get("id").and_then(Value::as_str) == Some(id))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| "No API key with that id".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    struct Fixture {
        _dir: tempfile::TempDir,
        path: PathBuf,
        store: ApiKeyStore,
    }

    fn hash(secret: &str) -> String {
        hex::encode(Sha256::digest(secret.as_bytes()))
    }

    /// Projects alpha and beta. Keys: `adm` (alpha, admin), `wr` (alpha, write),
    /// `ctx` (alpha, context only), `both` (alpha and beta), `beta` (beta only).
    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        for project in ["alpha", "beta"] {
            let ax = dir.path().join(project).join(".ax");
            std::fs::create_dir_all(&ax).unwrap();
            std::fs::write(ax.join("ax.db"), "").unwrap();
        }
        let document = json!({
            "public_url": "https://ax.example.com/",
            "oauth": {"issuer": "https://issuer.example.com/", "jwks_uri": "https://issuer.example.com/jwks"},
            "projects": [
                {"id": "alpha", "root": dir.path().join("alpha"), "subjects": ["ann"], "write_subjects": ["ann"]},
                {"id": "beta", "root": dir.path().join("beta"), "subjects": ["bob"]}
            ],
            "api_keys": [
                {"id": "adm", "sha256": hash("adm-secret"), "projects": ["alpha"], "write": true, "admin": true},
                {"id": "wr", "sha256": hash("wr-secret"), "projects": ["alpha"], "write": true},
                {"id": "ctx", "sha256": hash("ctx-secret"), "projects": ["alpha"]},
                {"id": "both", "sha256": hash("both-secret"), "projects": ["alpha", "beta"], "write": true},
                {"id": "beta", "sha256": hash("beta-secret"), "projects": ["beta"], "write": true, "admin": true}
            ],
            "allowed_origins": ["https://app.example.com"]
        });
        let path = dir.path().join("remote-mcp.json");
        std::fs::write(&path, serde_json::to_string_pretty(&document).unwrap()).unwrap();
        let config = RemoteConfig::load(&path).unwrap();
        Fixture {
            store: ApiKeyStore::from_file(config.api_keys, path.clone()),
            path,
            _dir: dir,
        }
    }

    fn admin() -> Caller {
        Caller {
            project: "alpha".into(),
            key_id: Some("adm".into()),
            write: true,
            admin: true,
        }
    }

    /// A client token with `admin:clients` and write access, but no admin grant.
    fn client() -> Caller {
        Caller {
            project: "alpha".into(),
            key_id: None,
            write: true,
            admin: false,
        }
    }

    fn call(f: &Fixture, caller: &Caller, params: Value) -> Result<Value, String> {
        f.store.tool(caller, &params, &mut Vec::new())
    }

    fn on_disk(f: &Fixture) -> Value {
        serde_json::from_str(&std::fs::read_to_string(&f.path).unwrap()).unwrap()
    }

    fn ids(value: &Value) -> Vec<String> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["id"].as_str().unwrap().to_owned())
            .collect()
    }

    fn in_memory(f: &Fixture) -> Vec<(String, bool, bool)> {
        f.store
            .current()
            .iter()
            .map(|k| (k.id.clone(), k.write, k.admin))
            .collect()
    }

    fn row<'a>(out: &'a Value, id: &str) -> &'a Value {
        out["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["id"] == id)
            .unwrap_or_else(|| panic!("no row {id} in {out}"))
    }

    #[test]
    fn the_list_shows_this_projects_keys_without_any_hash() {
        let f = fixture();
        for params in [
            json!({}),
            json!({"action": "list"}),
            json!({"action": null}),
        ] {
            let out = call(&f, &admin(), params).unwrap();
            assert_eq!(ids(&out["keys"]), ["adm", "wr", "ctx", "both"]);
            assert_eq!(out["text"], "4 API keys");
            assert_eq!(out["project"], "alpha");
            assert_eq!(out["writable"], true);
            assert_eq!(out["can"], json!({"write": true, "admin": true}));
            assert_eq!(
                row(&out, "adm"),
                &json!({"id":"adm","projects":["alpha"],"write":true,"admin":true,"editable":true,"current":true})
            );
            assert_eq!(
                row(&out, "ctx"),
                &json!({"id":"ctx","projects":["alpha"],"write":false,"admin":false,"editable":true,"current":false})
            );
            // A key that also covers another project is shown, locked.
            assert_eq!(row(&out, "both")["editable"], false);
            assert_eq!(row(&out, "both")["projects"], json!(["alpha", "beta"]));
            let text = out.to_string();
            for secret in [
                "adm-secret",
                "wr-secret",
                "ctx-secret",
                "both-secret",
                "beta-secret",
            ] {
                assert!(!text.contains(&hash(secret)), "hash of {secret} in {text}");
            }
            assert!(!text.contains("sha256"), "{text}");
        }
        // A caller without the admin grant sees admin keys as locked.
        let out = call(&f, &client(), json!({})).unwrap();
        assert_eq!(row(&out, "adm")["editable"], false);
        assert_eq!(row(&out, "wr")["editable"], true);
        assert_eq!(out["can"], json!({"write": true, "admin": false}));
        // The other project sees only its own keys.
        let beta = Caller {
            project: "beta".into(),
            ..admin()
        };
        assert_eq!(
            ids(&call(&f, &beta, json!({})).unwrap()["keys"]),
            ["both", "beta"]
        );
    }

    #[test]
    fn a_created_key_is_returned_once_saved_as_a_hash_and_works_at_once() {
        let f = fixture();
        let mut audit = Vec::new();
        let out = f
            .store
            .tool(
                &admin(),
                &json!({"action":"create","id":"ci-1","write":true}),
                &mut audit,
            )
            .unwrap();
        let secret = out["key"].as_str().unwrap().to_owned();
        assert!(secret.starts_with("axk_") && secret.len() == 68, "{secret}");
        assert!(secret[4..].bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(out["id"], "ci-1");
        assert_eq!(
            row(&out, "ci-1"),
            &json!({"id":"ci-1","projects":["alpha"],"write":true,"admin":false,"editable":true,"current":false})
        );
        // In the file: the hash, this project only, and never the key itself.
        let disk = on_disk(&f);
        let saved = disk["api_keys"].as_array().unwrap().last().unwrap();
        assert_eq!(
            saved,
            &json!({"id":"ci-1","sha256":hash(&secret),"projects":["alpha"],"write":true})
        );
        assert!(!std::fs::read_to_string(&f.path).unwrap().contains(&secret));
        // In the running server.
        let live = f.store.current();
        let key = live.iter().find(|k| k.id == "ci-1").unwrap();
        assert_eq!(
            (key.sha256.as_str(), key.write, key.admin),
            (hash(&secret).as_str(), true, false)
        );
        assert_eq!(key.projects, ["alpha"]);
        // The audit row names the key and its grants, and holds neither key nor hash.
        assert_eq!(
            audit,
            [Audit {
                event: "api_key.created",
                key: "ci-1".into(),
                details: json!({"project":"alpha","write":true,"admin":false})
            }]
        );
        // No later answer repeats it.
        let later = call(&f, &admin(), json!({})).unwrap().to_string();
        assert!(
            !later.contains(&secret) && !later.contains(&hash(&secret)),
            "{later}"
        );
        // Two keys are never the same.
        let other = call(
            &f,
            &admin(),
            json!({"action":"create","id":"ci-2","write":true,"admin":true}),
        )
        .unwrap();
        assert_ne!(other["key"], out["key"]);
        assert_eq!(on_disk(&f)["api_keys"][6]["admin"], true);
        // Defaults: no write, no admin.
        let plain = call(&f, &admin(), json!({"action":"create","id":"ro"})).unwrap();
        assert_eq!(row(&plain, "ro")["write"], false);
        assert_eq!(row(&plain, "ro")["admin"], false);
    }

    #[test]
    fn the_rewrite_keeps_every_other_field_and_value_and_still_loads() {
        let f = fixture();
        let before = on_disk(&f);
        call(
            &f,
            &admin(),
            json!({"action":"create","id":"new","write":true}),
        )
        .unwrap();
        call(
            &f,
            &admin(),
            json!({"action":"set_grants","id":"wr","write":false,"admin":false}),
        )
        .unwrap();
        call(&f, &admin(), json!({"action":"remove","id":"ctx"})).unwrap();
        let after = on_disk(&f);
        // Not canonicalized, not reordered: exactly what the owner wrote.
        for field in ["public_url", "oauth", "projects", "allowed_origins"] {
            assert_eq!(after[field], before[field], "{field}");
        }
        assert_eq!(
            after.as_object().unwrap().keys().collect::<Vec<_>>(),
            before.as_object().unwrap().keys().collect::<Vec<_>>()
        );
        // Untouched keys are byte for byte the same entries.
        for id in ["adm", "both", "beta"] {
            let pick = |doc: &Value| {
                doc["api_keys"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|k| k["id"] == id)
                    .cloned()
            };
            assert_eq!(pick(&after), pick(&before), "{id}");
        }
        assert_eq!(
            ids(&after["api_keys"]),
            ["adm", "wr", "both", "beta", "new"]
        );
        // The server and the CLI load it.
        let loaded = RemoteConfig::load(&f.path).unwrap();
        assert_eq!(loaded.api_keys.len(), 5);
        // No temporary file is left behind.
        let leftovers: Vec<_> = std::fs::read_dir(f.path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn grants_change_in_the_file_and_in_the_running_server() {
        let f = fixture();
        let mut audit = Vec::new();
        let out = f
            .store
            .tool(
                &admin(),
                &json!({"action":"set_grants","id":"wr","write":true,"admin":true}),
                &mut audit,
            )
            .unwrap();
        assert_eq!(row(&out, "wr")["admin"], true);
        assert_eq!(on_disk(&f)["api_keys"][1]["admin"], true);
        assert!(in_memory(&f).contains(&("wr".into(), true, true)));
        assert_eq!(
            audit,
            [Audit {
                event: "api_key.grants_changed",
                key: "wr".into(),
                details: json!({"project":"alpha","write":true,"admin":true})
            }]
        );
        // Taking admin away removes the field, as a hand-written file has it.
        call(
            &f,
            &admin(),
            json!({"action":"set_grants","id":"wr","write":true,"admin":false}),
        )
        .unwrap();
        assert!(on_disk(&f)["api_keys"][1].get("admin").is_none());
        assert!(in_memory(&f).contains(&("wr".into(), true, false)));
        call(
            &f,
            &admin(),
            json!({"action":"set_grants","id":"wr","write":false,"admin":false}),
        )
        .unwrap();
        assert_eq!(on_disk(&f)["api_keys"][1]["write"], false);
        assert!(in_memory(&f).contains(&("wr".into(), false, false)));
        // Its hash and projects never move.
        assert_eq!(on_disk(&f)["api_keys"][1]["sha256"], hash("wr-secret"));
        assert_eq!(on_disk(&f)["api_keys"][1]["projects"], json!(["alpha"]));
    }

    #[test]
    fn a_removed_key_is_gone_from_the_file_and_from_the_running_server() {
        let f = fixture();
        let mut audit = Vec::new();
        let out = f
            .store
            .tool(&admin(), &json!({"action":"remove","id":"wr"}), &mut audit)
            .unwrap();
        assert_eq!(ids(&out["keys"]), ["adm", "ctx", "both"]);
        assert_eq!(
            ids(&on_disk(&f)["api_keys"]),
            ["adm", "ctx", "both", "beta"]
        );
        assert!(!f.store.current().iter().any(|k| k.id == "wr"));
        assert_eq!(
            audit,
            [Audit {
                event: "api_key.removed",
                key: "wr".into(),
                details: json!({"project":"alpha"})
            }]
        );
        assert_eq!(
            call(&f, &admin(), json!({"action":"remove","id":"wr"})).unwrap_err(),
            "No API key with that id"
        );
    }

    /// Rule 1: only keys of the connection's own, single project.
    #[test]
    fn a_key_of_another_project_cannot_be_reached_from_here() {
        let f = fixture();
        let before = (std::fs::read_to_string(&f.path).unwrap(), in_memory(&f));
        let locked =
            "This key also covers other projects; change it in the server's configuration file";
        for (id, expected) in [("both", locked), ("beta", locked)] {
            for params in [
                json!({"action":"remove","id":id}),
                json!({"action":"set_grants","id":id,"write":false,"admin":false}),
                json!({"action":"set_grants","id":id,"write":true,"admin":true}),
            ] {
                let mut audit = Vec::new();
                assert_eq!(
                    f.store.tool(&admin(), &params, &mut audit).unwrap_err(),
                    expected,
                    "{params}"
                );
                assert_eq!(audit.len(), 1);
                assert_eq!(audit[0].event, "api_key.denied");
                assert_eq!(audit[0].key, id);
            }
        }
        // A new key is always for this project; a projects argument is not a way around it.
        let out = call(
            &f,
            &admin(),
            json!({"action":"create","id":"sneak","projects":["beta"],"project":"beta"}),
        )
        .unwrap();
        assert_eq!(row(&out, "sneak")["projects"], json!(["alpha"]));
        assert_eq!(on_disk(&f)["api_keys"][5]["projects"], json!(["alpha"]));
        call(&f, &admin(), json!({"action":"remove","id":"sneak"})).unwrap();
        assert_eq!(
            (
                std::fs::read_to_string(&f.path).unwrap().trim().to_owned(),
                in_memory(&f)
            ),
            (before.0.trim().to_owned(), before.1)
        );
    }

    /// Rule 2, and input that is not what it should be.
    #[test]
    fn input_is_validated_and_nothing_is_saved() {
        let f = fixture();
        let before = std::fs::read_to_string(&f.path).unwrap();
        let long = "x".repeat(65);
        let cases = [
            (
                json!({"action":"create","id":"a","admin":true}),
                "A key with the admin grant must also have write access",
            ),
            (
                json!({"action":"create","id":"a","write":false,"admin":true}),
                "A key with the admin grant must also have write access",
            ),
            (
                json!({"action":"set_grants","id":"wr","write":false,"admin":true}),
                "A key with the admin grant must also have write access",
            ),
            (json!({"action":"create"}), "id is required"),
            (json!({"action":"create","id":null}), "id is required"),
            (json!({"action":"create","id":7}), "id must be text"),
            (
                json!({"action":"create","id":""}),
                "id must be 1 to 64 letters, digits, - or _",
            ),
            (
                json!({"action":"create","id":long}),
                "id must be 1 to 64 letters, digits, - or _",
            ),
            (
                json!({"action":"create","id":"a b"}),
                "id must be 1 to 64 letters, digits, - or _",
            ),
            (
                json!({"action":"create","id":"a\n"}),
                "id must be 1 to 64 letters, digits, - or _",
            ),
            (
                json!({"action":"create","id":"../x"}),
                "id must be 1 to 64 letters, digits, - or _",
            ),
            (
                json!({"action":"create","id":"sleutel\u{e9}"}),
                "id must be 1 to 64 letters, digits, - or _",
            ),
            (
                json!({"action":"create","id":"adm"}),
                "An API key with the id \"adm\" already exists",
            ),
            // An id of another project is taken too, without saying whose it is.
            (
                json!({"action":"create","id":"beta"}),
                "An API key with the id \"beta\" already exists",
            ),
            (
                json!({"action":"create","id":"a","write":"yes"}),
                "write must be true or false",
            ),
            (
                json!({"action":"create","id":"a","write":true,"admin":1}),
                "admin must be true or false",
            ),
            (
                json!({"action":"set_grants","id":"wr"}),
                "write is required: true or false",
            ),
            (
                json!({"action":"set_grants","id":"wr","write":true}),
                "admin is required: true or false",
            ),
            (
                json!({"action":"set_grants","id":"ghost","write":true,"admin":false}),
                "No API key with that id",
            ),
            (
                json!({"action":"set_grants","write":true,"admin":false}),
                "id is required",
            ),
            (json!({"action":"remove"}), "id is required"),
            (
                json!({"action":"remove","id":"ghost"}),
                "No API key with that id",
            ),
            (
                json!({"action":"remove","id":"x".repeat(5000)}),
                "No API key with that id",
            ),
            (json!({"action":"remove","id":["wr"]}), "id must be text"),
            (json!({"action":7}), "action must be text"),
            (
                json!({"action":"drop"}),
                "Unknown action \"drop\". Use list, create, set_grants or remove",
            ),
        ];
        for (params, expected) in cases {
            assert_eq!(
                call(&f, &admin(), params.clone()).unwrap_err(),
                expected,
                "{params}"
            );
        }
        assert_eq!(std::fs::read_to_string(&f.path).unwrap(), before);
        assert_eq!(f.store.current().len(), 5);
        // A long unknown action is not echoed back in full.
        let error = call(&f, &admin(), json!({"action":"z".repeat(9000)})).unwrap_err();
        assert!(error.len() < 120, "{}", error.len());
    }

    /// Rule 3: the caller keeps its own way in.
    #[test]
    fn the_caller_cannot_remove_or_weaken_the_key_it_is_connected_with() {
        let f = fixture();
        let before = std::fs::read_to_string(&f.path).unwrap();
        let mut audit = Vec::new();
        assert_eq!(
            f.store
                .tool(&admin(), &json!({"action":"remove","id":"adm"}), &mut audit)
                .unwrap_err(),
            "You cannot remove the key you are connected with"
        );
        for params in [
            json!({"action":"set_grants","id":"adm","write":true,"admin":false}),
            json!({"action":"set_grants","id":"adm","write":false,"admin":false}),
        ] {
            assert_eq!(
                f.store.tool(&admin(), &params, &mut audit).unwrap_err(),
                "You cannot take the admin grant from the key you are connected with"
            );
        }
        assert_eq!(
            audit
                .iter()
                .map(|a| (a.event, a.key.as_str()))
                .collect::<Vec<_>>(),
            [("api_key.denied", "adm"); 3]
        );
        assert_eq!(std::fs::read_to_string(&f.path).unwrap(), before);
        assert!(in_memory(&f).contains(&("adm".into(), true, true)));
        // Saving its own grants unchanged is allowed, and another admin key may remove it.
        call(
            &f,
            &admin(),
            json!({"action":"set_grants","id":"adm","write":true,"admin":true}),
        )
        .unwrap();
        call(
            &f,
            &admin(),
            json!({"action":"set_grants","id":"wr","write":true,"admin":true}),
        )
        .unwrap();
        let other = Caller {
            key_id: Some("wr".into()),
            ..admin()
        };
        call(&f, &other, json!({"action":"remove","id":"adm"})).unwrap();
        assert!(!f.store.current().iter().any(|k| k.id == "adm"));
    }

    /// A client token with `admin:clients` holds no admin grant, so it cannot
    /// make itself one through a key.
    #[test]
    fn nobody_hands_out_or_touches_a_grant_they_do_not_hold() {
        let f = fixture();
        let before = std::fs::read_to_string(&f.path).unwrap();
        let needs_admin = "Only a caller with the admin grant can give a key the admin grant";
        let above = "This key holds a grant you do not have yourself";
        let reader = Caller {
            write: false,
            ..client()
        };
        let cases = [
            (
                client(),
                json!({"action":"create","id":"up","write":true,"admin":true}),
                needs_admin,
            ),
            (
                client(),
                json!({"action":"set_grants","id":"wr","write":true,"admin":true}),
                needs_admin,
            ),
            (
                client(),
                json!({"action":"set_grants","id":"adm","write":true,"admin":false}),
                above,
            ),
            (
                client(),
                json!({"action":"set_grants","id":"adm","write":false,"admin":false}),
                above,
            ),
            (client(), json!({"action":"remove","id":"adm"}), above),
            (
                reader.clone(),
                json!({"action":"create","id":"up","write":true}),
                "Only a caller with write access can give a key write access",
            ),
            (
                reader.clone(),
                json!({"action":"set_grants","id":"ctx","write":true,"admin":false}),
                "Only a caller with write access can give a key write access",
            ),
            (
                reader.clone(),
                json!({"action":"set_grants","id":"wr","write":false,"admin":false}),
                above,
            ),
            (reader.clone(), json!({"action":"remove","id":"wr"}), above),
        ];
        for (caller, params, expected) in cases {
            let mut audit = Vec::new();
            assert_eq!(
                f.store.tool(&caller, &params, &mut audit).unwrap_err(),
                expected,
                "{params}"
            );
            assert_eq!(audit.len(), 1, "{params}");
            assert_eq!(audit[0].event, "api_key.denied");
            assert_eq!(audit[0].details, json!({"reason": expected}));
        }
        assert_eq!(std::fs::read_to_string(&f.path).unwrap(), before);
        // What it does hold, it can manage.
        call(
            &f,
            &client(),
            json!({"action":"create","id":"mine","write":true}),
        )
        .unwrap();
        call(
            &f,
            &client(),
            json!({"action":"set_grants","id":"mine","write":false,"admin":false}),
        )
        .unwrap();
        call(&f, &client(), json!({"action":"remove","id":"mine"})).unwrap();
        call(&f, &reader, json!({"action":"create","id":"ro"})).unwrap();
        call(&f, &reader, json!({"action":"remove","id":"ctx"})).unwrap();
    }

    /// Rule 4: the file first. If saving stops between the temporary file and
    /// the rename, neither the file nor the running server has changed.
    #[test]
    fn a_failed_save_changes_neither_the_file_nor_the_running_server() {
        let f = fixture();
        let before = (std::fs::read_to_string(&f.path).unwrap(), in_memory(&f));
        f.store.0.fail_rename.store(true, Ordering::SeqCst);
        for params in [
            json!({"action":"create","id":"lost","write":true}),
            json!({"action":"set_grants","id":"wr","write":false,"admin":false}),
            json!({"action":"remove","id":"wr"}),
        ] {
            let mut audit = Vec::new();
            let error = f.store.tool(&admin(), &params, &mut audit).unwrap_err();
            assert!(
                error.starts_with("The configuration file cannot be saved"),
                "{error}"
            );
            assert!(
                audit.is_empty(),
                "a change that did not happen is not audited as one: {audit:?}"
            );
            assert_eq!(
                (std::fs::read_to_string(&f.path).unwrap(), in_memory(&f)),
                before,
                "{params}"
            );
        }
        let leftovers = std::fs::read_dir(f.path.parent().unwrap())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            })
            .count();
        assert_eq!(leftovers, 0);
        // And it works again afterwards.
        f.store.0.fail_rename.store(false, Ordering::SeqCst);
        call(&f, &admin(), json!({"action":"remove","id":"wr"})).unwrap();
    }

    /// Rule 6.
    #[test]
    fn without_a_configuration_file_keys_are_listed_but_not_changed() {
        let f = fixture();
        let store = ApiKeyStore::fixed(f.store.current().to_vec());
        let out = store.tool(&admin(), &json!({}), &mut Vec::new()).unwrap();
        assert_eq!(out["writable"], false);
        assert_eq!(ids(&out["keys"]), ["adm", "wr", "ctx", "both"]);
        for params in [
            json!({"action":"create","id":"a"}),
            json!({"action":"set_grants","id":"wr","write":false,"admin":false}),
            json!({"action":"remove","id":"wr"}),
        ] {
            assert_eq!(
                store.tool(&admin(), &params, &mut Vec::new()).unwrap_err(),
                "This server was not started from a configuration file, so API keys cannot be saved"
            );
        }
        assert_eq!(store.current().len(), 5);
    }

    #[test]
    fn a_file_that_no_longer_loads_is_left_alone() {
        let f = fixture();
        let memory = in_memory(&f);
        for broken in [
            "{ not json".to_string(),
            "[]".to_string(),
            // An unknown field: the server refuses such a file at start, so it is not rewritten.
            std::fs::read_to_string(&f.path).unwrap().replacen(
                "\"public_url\"",
                "\"extra\": 1, \"public_url\"",
                1,
            ),
        ] {
            std::fs::write(&f.path, &broken).unwrap();
            let error = call(&f, &admin(), json!({"action":"create","id":"a"})).unwrap_err();
            assert!(error.contains("fix it on the server first"), "{error}");
            assert_eq!(std::fs::read_to_string(&f.path).unwrap(), broken);
            assert_eq!(in_memory(&f), memory);
        }
        std::fs::remove_file(&f.path).unwrap();
        let error = call(&f, &admin(), json!({"action":"create","id":"a"})).unwrap_err();
        assert!(
            error.starts_with("The configuration file cannot be read"),
            "{error}"
        );
        assert!(
            !error.contains(f.path.to_str().unwrap()),
            "no server path in an answer: {error}"
        );
        assert!(!f.path.exists());
    }

    #[test]
    fn a_key_added_by_hand_since_the_start_is_kept_and_taken_into_use() {
        let f = fixture();
        let mut document = on_disk(&f);
        document["api_keys"].as_array_mut().unwrap().push(
            json!({"id":"by-hand","sha256":hash("hand-secret"),"projects":["alpha"],"write":true}),
        );
        std::fs::write(&f.path, serde_json::to_string_pretty(&document).unwrap()).unwrap();
        assert!(!f.store.current().iter().any(|k| k.id == "by-hand"));
        call(&f, &admin(), json!({"action":"remove","id":"ctx"})).unwrap();
        assert_eq!(
            ids(&on_disk(&f)["api_keys"]),
            ["adm", "wr", "both", "beta", "by-hand"]
        );
        assert!(f.store.current().iter().any(|k| k.id == "by-hand"));
    }

    #[test]
    fn the_number_of_keys_is_bounded() {
        let f = fixture();
        for n in 0..(MAX_KEYS - 5) {
            call(
                &f,
                &admin(),
                json!({"action":"create","id":format!("k{n}")}),
            )
            .unwrap();
        }
        assert_eq!(
            call(&f, &admin(), json!({"action":"create","id":"one-more"})).unwrap_err(),
            "This server holds at most 200 API keys"
        );
        assert_eq!(f.store.current().len(), MAX_KEYS);
    }

    /// Two admins at once: every change lands, in the file and in the server.
    #[test]
    fn changes_made_at_the_same_moment_all_land() {
        let f = fixture();
        std::thread::scope(|scope| {
            for n in 0..12 {
                let store = f.store.clone();
                scope.spawn(move || {
                    store
                        .tool(
                            &admin(),
                            &json!({"action":"create","id":format!("t{n}"),"write":true}),
                            &mut Vec::new(),
                        )
                        .unwrap();
                });
            }
            let store = f.store.clone();
            scope.spawn(move || {
                store
                    .tool(
                        &admin(),
                        &json!({"action":"remove","id":"ctx"}),
                        &mut Vec::new(),
                    )
                    .unwrap();
            });
        });
        let mut disk = ids(&on_disk(&f)["api_keys"]);
        let mut live: Vec<String> = f.store.current().iter().map(|k| k.id.clone()).collect();
        disk.sort();
        live.sort();
        assert_eq!(disk, live);
        assert_eq!(disk.len(), 5 + 12 - 1);
        assert!(!disk.contains(&"ctx".to_string()));
        RemoteConfig::load(&f.path).unwrap();
    }

    #[test]
    fn the_definition_names_every_action() {
        let definition = definition();
        assert_eq!(definition["name"], "ax_api_keys");
        assert_eq!(
            definition["inputSchema"]["properties"]["action"]["enum"],
            json!(["list", "create", "set_grants", "remove"])
        );
        assert!(definition["inputSchema"]["properties"]
            .get("sha256")
            .is_none());
    }
}

//! Shared ax servers: saved connections whose team agents, skills and rules
//! AX Admin pulls (`ax_policy_index action=export`) and keeps in a cache, so
//! the Shared overview shows them as "Shared by server <name>" also when the
//! server cannot be reached. The pull is one tool call per server, every 15
//! minutes and on request.
//!
//! The choice of servers lives in `<home>/shared-servers.json`, the pulled
//! items in `<home>/shared-cache/<connection>.json`. Neither holds a
//! credential: the key stays in the operating system's credential store.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// How often the servers are pulled in the background.
pub const PULL_EVERY: Duration = Duration::from_secs(15 * 60);
const MAX_ITEMS: usize = 2000;
const MAX_TEXT: usize = 512 * 1024;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Choice {
    #[serde(default)]
    servers: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    enabled: bool,
}

/// One pulled item.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CachedItem {
    pub kind: String,
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub path: Option<String>,
}

/// What the last pull of one server brought.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cache {
    pub connection_id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub project: Option<String>,
    /// The last pull that worked (ms).
    #[serde(default)]
    pub synced_at: Option<i64>,
    /// The last attempt (ms), worked or not.
    #[serde(default)]
    pub tried_at: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub items: Vec<CachedItem>,
}

/// The shared-server choice and cache of one AX Admin home.
pub struct SharedServers {
    file: PathBuf,
    cache_dir: PathBuf,
    lock: std::sync::Mutex<()>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// A connection id is a uuid; anything else never becomes a file name.
fn safe_name(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl SharedServers {
    pub fn new(home: &Path) -> Self {
        Self {
            file: home.join("shared-servers.json"),
            cache_dir: home.join("shared-cache"),
            lock: std::sync::Mutex::new(()),
        }
    }

    fn load(&self) -> Choice {
        std::fs::read_to_string(&self.file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Whether AX Admin pulls from this connection.
    pub fn enabled(&self, id: &str) -> bool {
        self.load().servers.get(id).is_some_and(|e| e.enabled)
    }

    /// Every connection AX Admin pulls from.
    pub fn enabled_ids(&self) -> Vec<String> {
        self.load()
            .servers
            .into_iter()
            .filter(|(_, e)| e.enabled)
            .map(|(id, _)| id)
            .collect()
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        if !safe_name(id) {
            return Err("Unknown connection".into());
        }
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut choice = self.load();
        if enabled {
            choice
                .servers
                .insert(id.to_string(), Entry { enabled: true });
        } else {
            choice.servers.remove(id);
        }
        let text = serde_json::to_string_pretty(&choice).map_err(|e| e.to_string())?;
        write_atomic(&self.file, &text)
    }

    fn cache_path(&self, id: &str) -> Option<PathBuf> {
        safe_name(id).then(|| self.cache_dir.join(format!("{id}.json")))
    }

    pub fn cache(&self, id: &str) -> Option<Cache> {
        let path = self.cache_path(id)?;
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
    }

    pub fn save_cache(&self, cache: &Cache) -> Result<(), String> {
        let path = self
            .cache_path(&cache.connection_id)
            .ok_or("Unknown connection")?;
        let text = serde_json::to_string(cache).map_err(|e| e.to_string())?;
        write_atomic(&path, &text)
    }

    /// Forget the cache of a connection that is no longer pulled or saved.
    pub fn drop_cache(&self, id: &str) {
        if let Some(path) = self.cache_path(id) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// The items of every enabled server, as `ax_policy_index action=shared`
    /// takes them in `external`.
    pub fn external(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for id in self.enabled_ids() {
            let Some(cache) = self.cache(&id) else {
                continue;
            };
            let name = match &cache.project {
                Some(p) if !p.is_empty() => format!("{} ({p})", cache.name),
                _ => cache.name.clone(),
            };
            for item in &cache.items {
                out.push(json!({
                    "kind": item.kind,
                    "id": item.id,
                    "text": item.text,
                    "path": item.path,
                    "sourceId": cache.connection_id,
                    "sourceName": name,
                    "sourceLocation": cache.url,
                    "syncedAt": cache.synced_at,
                }));
            }
        }
        out
    }
}

/// The items of an `ax_policy_index action=export` answer (its structured
/// content, or the JSON text of its first content block).
pub fn items_from_answer(answer: &Value) -> Result<(Option<String>, Vec<CachedItem>), String> {
    if answer.get("isError") == Some(&Value::Bool(true)) {
        let text = answer
            .pointer("/content/0/text")
            .and_then(Value::as_str)
            .unwrap_or("The server refused the export");
        return Err(text.chars().take(300).collect());
    }
    let parsed;
    let body = match answer.get("structuredContent") {
        Some(v) if v.is_object() => v,
        _ => {
            let text = answer
                .pointer("/content/0/text")
                .and_then(Value::as_str)
                .ok_or("The server sent no export (an older ax?)")?;
            parsed = serde_json::from_str::<Value>(text)
                .map_err(|_| "The server sent no export (an older ax?)".to_string())?;
            &parsed
        }
    };
    let list = body
        .get("items")
        .and_then(Value::as_array)
        .ok_or("The server sent no export (an older ax?)")?;
    let project = body
        .get("project")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut items = Vec::new();
    for v in list.iter().take(MAX_ITEMS) {
        let Ok(item) = serde_json::from_value::<CachedItem>(v.clone()) else {
            continue;
        };
        if !matches!(item.kind.as_str(), "rule" | "skill" | "agent")
            || item.text.len() > MAX_TEXT
            || item.id.is_empty()
        {
            continue;
        }
        items.push(item);
    }
    Ok((project, items))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_and_cache_survive_and_feed_the_overview() {
        let dir = tempfile::tempdir().unwrap();
        let s = SharedServers::new(dir.path());
        let id = "6f1c2d1e-aaaa-bbbb-cccc-000000000001";
        assert!(!s.enabled(id));
        s.set_enabled(id, true).unwrap();
        assert!(s.enabled(id));
        assert!(s.set_enabled("../evil", true).is_err());
        s.save_cache(&Cache {
            connection_id: id.into(),
            name: "Team ax".into(),
            url: "https://ax.example.com/projects/team/mcp".into(),
            project: Some("team".into()),
            synced_at: Some(42),
            tried_at: Some(42),
            error: None,
            items: vec![CachedItem {
                kind: "rule".into(),
                id: "tabs".into(),
                text: "---\nid: tabs\n---\nTabs.\n".into(),
                path: Some(".agents/rules/tabs.mdc".into()),
            }],
        })
        .unwrap();
        let ext = s.external();
        assert_eq!(ext.len(), 1);
        assert_eq!(ext[0]["sourceName"], "Team ax (team)");
        assert_eq!(ext[0]["syncedAt"], 42);
        // The files hold no secret: only names, addresses and policy text.
        let raw = std::fs::read_to_string(dir.path().join("shared-servers.json")).unwrap();
        assert!(!raw.contains("key"));
        s.set_enabled(id, false).unwrap();
        assert!(s.external().is_empty(), "a server that is off is not shown");
        // Its cache is kept for when it is turned on again.
        assert!(s.cache(id).is_some());
    }

    #[test]
    fn an_export_is_read_from_structured_content_or_text() {
        let answer = json!({"structuredContent": {"project": "team", "items": [
            {"kind": "agent", "id": "review", "text": "x", "path": null},
            {"kind": "macro", "id": "m", "text": "x"},
            {"kind": "rule", "id": "", "text": "x"}
        ]}});
        let (project, items) = items_from_answer(&answer).unwrap();
        assert_eq!(project.as_deref(), Some("team"));
        assert_eq!(items.len(), 1);
        let text = json!({"content": [{"type": "text", "text": "{\"items\": [{\"kind\": \"skill\", \"id\": \"s\", \"text\": \"t\"}]}"}]});
        assert_eq!(items_from_answer(&text).unwrap().1.len(), 1);
        let refused =
            json!({"isError": true, "content": [{"type": "text", "text": "Only action=index"}]});
        assert!(items_from_answer(&refused)
            .unwrap_err()
            .contains("Only action"));
    }
}

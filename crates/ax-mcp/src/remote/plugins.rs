//! `ax_plugins` on the remote server: the extractor plugins of the project of
//! the connection, whether each may run, and (slice L) trusting them
//! (docs/specs/remote-admin-settings-rest/SPEC-F.md and SPEC-L.md).
//!
//! A trusted process plugin is a program the server starts with its own
//! rights, so the list says what each plugin runs and every change of trust
//! is audited.

use std::path::Path;

use serde_json::{json, Value};

/// One row for the audit table.
pub struct Audit {
    pub event: &'static str,
    /// The plugin's name.
    pub plugin: String,
    pub details: Value,
}

pub fn definition() -> Value {
    json!({
        "name": "ax_plugins",
        "description": "Remote MCP only. The extractor plugins of this project. list (default) shows name, file extensions, kind (process or wasm), what each runs and whether it is trusted to run. trust lets a plugin run from now on: a process plugin is a program the server starts with its own rights for every matching file. untrust stops that. Trust is bound to the plugin's files; a changed plugin must be trusted again.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "trust", "untrust"], "description": "Default list" },
                "name": { "type": "string", "description": "For trust and untrust: the plugin's name" }
            },
            "additionalProperties": false
        }
    })
}

/// What a plugin runs, for the person who decides whether to trust it.
fn runs(manifest: &ax_plugins::PluginManifest) -> String {
    match (&manifest.wasm, &manifest.command) {
        (Some(module), _) => module.clone(),
        (None, Some(command)) => std::iter::once(command.as_str())
            .chain(manifest.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" "),
        (None, None) => String::new(),
    }
}

fn listing(root: &Path, store: Option<&Path>, text: Option<String>) -> Value {
    let plugins: Vec<Value> = ax_plugins::discover_plugins(root)
        .iter()
        .map(|plugin| {
            let trusted =
                store.is_some_and(|store| ax_plugins::trust::is_trusted_in(store, plugin));
            json!({
                "name": plugin.manifest.name,
                "extensions": plugin.manifest.extensions,
                "mode": if plugin.manifest.wasm.is_some() { "wasm" } else { "process" },
                "runs": runs(&plugin.manifest),
                "trusted": trusted,
            })
        })
        .collect();
    let trusted = plugins
        .iter()
        .filter(|p| p["trusted"] == json!(true))
        .count();
    let text = text.unwrap_or_else(|| match plugins.len() {
        0 => "No plugins in this project".to_string(),
        count => format!("{count} plugins, {trusted} trusted to run"),
    });
    json!({
        "text": text,
        "count": plugins.len(),
        "trustedCount": trusted,
        "plugins": plugins,
    })
}

/// Runs `ax_plugins` for the project at `root` against the trust store at
/// `store` (the machine's own, unless a test names another).
pub fn tool(
    root: &Path,
    args: &Value,
    store: Option<&Path>,
    audit: &mut Vec<Audit>,
) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    // The server adds a chat id to every tool; it means nothing here.
    if let Some(extra) = arguments
        .keys()
        .find(|key| !matches!(key.as_str(), "action" | "name" | "session"))
    {
        return Err(format!("unknown argument {extra:?}"));
    }
    let action = args.get("action").and_then(Value::as_str).unwrap_or("list");
    let trust = match action {
        "list" => return Ok(listing(root, store, None)),
        "trust" => true,
        "untrust" => false,
        other => {
            return Err(format!(
                "unknown action {other:?}: use list, trust or untrust"
            ))
        }
    };
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or("name is required")?;
    let plugin = ax_plugins::discover_plugins(root)
        .into_iter()
        .find(|plugin| plugin.manifest.name == name)
        .ok_or("no such plugin")?;
    let store = store.ok_or("This machine has no place to record trust")?;
    if trust {
        ax_plugins::trust::trust_in(store, &plugin)
    } else {
        ax_plugins::trust::untrust_in(store, &plugin)
    }
    .map_err(|_| "The trust store of this machine could not be written".to_string())?;
    audit.push(Audit {
        event: if trust {
            "plugin.trusted"
        } else {
            "plugin.untrusted"
        },
        plugin: plugin.manifest.name.clone(),
        details: json!({ "runs": runs(&plugin.manifest) }),
    });
    let text = if trust {
        format!("{name} is trusted to run")
    } else {
        format!("{name} is no longer trusted")
    };
    Ok(listing(root, Some(store), Some(text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(root: &Path, folder: &str, manifest: &str) {
        let dir = root.join(".ax/plugins").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
    }

    fn run(root: &Path, args: Value, store: Option<&Path>) -> Result<Value, String> {
        tool(root, &args, store, &mut Vec::new())
    }

    #[test]
    fn a_project_without_plugins_has_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let out = run(dir.path(), json!({}), None).unwrap();
        assert_eq!(out["count"], json!(0));
        assert_eq!(out["trustedCount"], json!(0));
        assert_eq!(out["plugins"], json!([]));
        assert_eq!(out["text"], "No plugins in this project");
    }

    #[test]
    fn the_list_says_what_each_plugin_runs_and_whether_it_may() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("trust.json");
        plugin(dir.path(), "proto", "name = \"proto\"\nextensions = [\".proto\"]\ncommand = \"/opt/tools/extract\"\nargs = [\"--key\", \"abc\"]\n");
        plugin(dir.path(), "shader", "name = \"shader\"\nextensions = [\".glsl\", \".wgsl\"]\nwasm = \"build/shader.wasm\"\n");
        plugin(dir.path(), "bare", "name = \"bare\"\n");
        let out = run(dir.path(), json!({}), Some(&store)).unwrap();
        assert_eq!(
            out["plugins"],
            json!([
                {"name": "bare", "extensions": [], "mode": "process", "runs": "", "trusted": false},
                {"name": "proto", "extensions": [".proto"], "mode": "process", "runs": "/opt/tools/extract --key abc", "trusted": false},
                {"name": "shader", "extensions": [".glsl", ".wgsl"], "mode": "wasm", "runs": "build/shader.wasm", "trusted": false},
            ])
        );
        assert_eq!(out["text"], "3 plugins, 0 trusted to run");
        assert!(!store.exists(), "listing writes nothing");
    }

    #[test]
    fn trust_is_recorded_per_plugin_and_ends_when_its_files_change() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("trust.json");
        plugin(dir.path(), "proto", "name = \"proto\"\ncommand = \"x\"\n");
        plugin(dir.path(), "other", "name = \"other\"\ncommand = \"y\"\n");
        let mut audit = Vec::new();
        let out = tool(
            dir.path(),
            &json!({"action":"trust","name":"proto"}),
            Some(&store),
            &mut audit,
        )
        .unwrap();
        assert_eq!(out["text"], "proto is trusted to run");
        assert_eq!(out["trustedCount"], json!(1));
        assert_eq!(out["plugins"][1]["trusted"], json!(true));
        assert_eq!(
            out["plugins"][0]["trusted"],
            json!(false),
            "only the named plugin"
        );
        assert_eq!(audit.len(), 1);
        assert_eq!(
            (audit[0].event, audit[0].plugin.as_str()),
            ("plugin.trusted", "proto")
        );
        assert_eq!(audit[0].details, json!({"runs": "x"}));

        std::fs::write(dir.path().join(".ax/plugins/proto/extra.sh"), "echo hi").unwrap();
        assert_eq!(
            run(dir.path(), json!({}), Some(&store)).unwrap()["trustedCount"],
            json!(0)
        );

        run(
            dir.path(),
            json!({"action":"trust","name":"proto"}),
            Some(&store),
        )
        .unwrap();
        let out = tool(
            dir.path(),
            &json!({"action":"untrust","name":"proto"}),
            Some(&store),
            &mut audit,
        )
        .unwrap();
        assert_eq!(out["text"], "proto is no longer trusted");
        assert_eq!(out["trustedCount"], json!(0));
        assert_eq!(audit.last().unwrap().event, "plugin.untrusted");
    }

    #[test]
    fn a_refused_call_records_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("trust.json");
        plugin(dir.path(), "proto", "name = \"proto\"\ncommand = \"x\"\n");
        let mut audit = Vec::new();
        for args in [
            json!({"action":"trust"}),
            json!({"action":"trust","name":"nobody"}),
            json!({"action":"trust","name":7}),
            json!({"action":"run","name":"proto"}),
            json!({"action":"trust","name":"proto","store":"/tmp/x"}),
            json!([]),
        ] {
            assert!(
                tool(dir.path(), &args, Some(&store), &mut audit).is_err(),
                "{args}"
            );
        }
        assert_eq!(
            tool(
                dir.path(),
                &json!({"action":"trust","name":"proto"}),
                None,
                &mut audit
            )
            .unwrap_err(),
            "This machine has no place to record trust"
        );
        assert!(audit.is_empty());
        assert!(!store.exists());
        // The chat id every remote tool may carry is not an argument of this tool.
        assert_eq!(
            run(dir.path(), json!({"session":"axs_1"}), Some(&store)).unwrap()["count"],
            json!(1)
        );
    }
}

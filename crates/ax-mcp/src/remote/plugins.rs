//! `ax_plugins` on the remote server: the extractor plugins of the project of
//! the connection, whether each may run, and trusting or untrusting one by
//! name (docs/specs/remote-admin-settings-rest/SPEC-F.md for the list).
//!
//! An answer names no command line, module file or path: those describe the
//! server machine. Trust is bound to the plugin's files as they are on the
//! server at that moment; a plugin that changes afterwards is not trusted.

use std::path::Path;

use serde_json::{json, Value};

pub fn definition() -> Value {
    json!({
        "name": "ax_plugins",
        "description": "Remote MCP only. Lists the extractor plugins of this project: name, file extensions, kind (process or wasm) and whether each is trusted to run. action=trust lets the named plugin run on the server machine, with its files as they are now; action=untrust takes that away.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["list", "trust", "untrust"], "description": "Default list."},
                "name": {"type": "string", "description": "The plugin, for trust and untrust."}
            },
            "additionalProperties": false
        }
    })
}

/// Whether these arguments change the trust store.
pub fn writes(args: &Value) -> bool {
    matches!(
        args.get("action").and_then(Value::as_str),
        Some("trust" | "untrust")
    )
}

/// Runs `ax_plugins` for the project at `root` against the trust store of
/// this machine.
pub fn tool(root: &Path, args: &Value) -> Result<Value, String> {
    tool_with(root, args, ax_plugins::trust_store_path().as_deref())
}

fn tool_with(root: &Path, args: &Value, store: Option<&Path>) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    // The server adds a chat id to every tool; it means nothing here.
    if arguments
        .keys()
        .any(|key| !matches!(key.as_str(), "session" | "action" | "name"))
    {
        return Err("ax_plugins takes action and name only".into());
    }
    let action = match arguments.get("action") {
        None => "list",
        Some(Value::String(action)) if matches!(action.as_str(), "list" | "trust" | "untrust") => {
            action.as_str()
        }
        Some(_) => return Err("action must be list, trust or untrust".into()),
    };
    let discovered = ax_plugins::discover_plugins(root);
    let mut changed = None;
    if action == "list" {
        if arguments.contains_key("name") {
            return Err("name is only for trust and untrust".into());
        }
    } else {
        let name = arguments
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .ok_or("name is required")?;
        let mut named = discovered.iter().filter(|p| p.manifest.name == name);
        let plugin = named
            .next()
            .ok_or_else(|| "No plugin with that name in this project".to_string())?;
        if named.next().is_some() {
            // Trusting by name must not pick one of two folders for the caller.
            return Err(
                "Two plugins in this project share that name; rename one on the machine first"
                    .into(),
            );
        }
        let store = store.ok_or("This machine has no home folder to keep plugin trust in")?;
        let result = if action == "trust" {
            ax_plugins::trust::trust_in(store, plugin)
        } else {
            ax_plugins::trust::untrust_in(store, plugin)
        };
        // The error of the store can name its path on the server machine.
        result
            .map_err(|_| "The plugin trust store on the server could not be changed".to_string())?;
        changed = Some(name.to_owned());
    }
    let plugins: Vec<Value> = discovered
        .iter()
        .map(|plugin| {
            let trusted =
                store.is_some_and(|store| ax_plugins::trust::is_trusted_in(store, plugin));
            json!({
                "name": plugin.manifest.name,
                "extensions": plugin.manifest.extensions,
                "mode": if plugin.manifest.wasm.is_some() { "wasm" } else { "process" },
                "trusted": trusted,
            })
        })
        .collect();
    let trusted = plugins
        .iter()
        .filter(|p| p["trusted"] == json!(true))
        .count();
    let text = match (&changed, plugins.len()) {
        (Some(name), _) if action == "trust" => format!("Trusted {name}"),
        (Some(name), _) => format!("Untrusted {name}"),
        (None, 0) => "No plugins in this project".to_string(),
        (None, count) => format!("{count} plugins, {trusted} trusted to run"),
    };
    let mut answer = json!({
        "text": text,
        "count": plugins.len(),
        "trustedCount": trusted,
        "plugins": plugins,
    });
    if let Some(name) = changed {
        answer["changed"] = json!(name);
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(root: &Path, folder: &str, manifest: &str) -> ax_plugins::LoadedPlugin {
        let dir = root.join(".ax/plugins").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
        ax_plugins::discover_plugins(root)
            .into_iter()
            .find(|p| p.dir.ends_with(folder))
            .unwrap()
    }

    #[test]
    fn a_project_without_plugins_has_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let out = tool_with(dir.path(), &json!({}), None).unwrap();
        assert_eq!(out["count"], json!(0));
        assert_eq!(out["trustedCount"], json!(0));
        assert_eq!(out["plugins"], json!([]));
        assert_eq!(out["text"], "No plugins in this project");
    }

    #[test]
    fn each_plugin_says_whether_it_may_run_and_nothing_about_the_machine() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("trust.json");
        let proto = plugin(
            dir.path(),
            "proto",
            "name = \"proto\"\nextensions = [\".proto\"]\ncommand = \"/opt/tools/extract\"\nargs = [\"--key\", \"abc\"]\n",
        );
        plugin(
            dir.path(),
            "shader",
            "name = \"shader\"\nextensions = [\".glsl\", \".wgsl\"]\nwasm = \"build/shader.wasm\"\n",
        );
        ax_plugins::trust::trust_in(&store, &proto).unwrap();

        let out = tool_with(dir.path(), &json!({}), Some(&store)).unwrap();
        assert_eq!(
            out["plugins"],
            json!([
                {"name": "proto", "extensions": [".proto"], "mode": "process", "trusted": true},
                {"name": "shader", "extensions": [".glsl", ".wgsl"], "mode": "wasm", "trusted": false},
            ])
        );
        assert_eq!(out["count"], json!(2));
        assert_eq!(out["trustedCount"], json!(1));
        assert_eq!(out["text"], "2 plugins, 1 trusted to run");
        let whole = out.to_string();
        for hidden in [
            "/opt/tools",
            "--key",
            "abc",
            "shader.wasm",
            dir.path().to_str().unwrap(),
        ] {
            assert!(!whole.contains(hidden), "{hidden} in {whole}");
        }

        // Trust is bound to the files: a changed plugin is not trusted any more.
        std::fs::write(dir.path().join(".ax/plugins/proto/extra.sh"), "echo hi").unwrap();
        let out = tool_with(dir.path(), &json!({}), Some(&store)).unwrap();
        assert_eq!(out["plugins"][0]["trusted"], json!(false));
        // Without a trust store nothing is trusted.
        let out = tool_with(dir.path(), &json!({}), None).unwrap();
        assert_eq!(out["trustedCount"], json!(0));
    }

    #[test]
    fn listing_changes_nothing_and_refuses_what_it_does_not_know() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("trust.json");
        plugin(dir.path(), "proto", "name = \"proto\"\ncommand = \"x\"\n");
        for args in [
            json!({"trust":"proto"}),
            json!({"name":"proto"}),
            json!({"action":"list","name":"proto"}),
            json!({"action":"run","name":"proto"}),
            json!({"action":7}),
            json!({"action":"trust"}),
            json!({"action":"trust","name":""}),
            json!({"action":"trust","name":7}),
            json!({"action":"trust","name":"absent"}),
            json!({"action":"untrust","name":"absent"}),
            json!({"action":"trust","name":"proto","path":"/tmp"}),
            json!([]),
            json!("proto"),
        ] {
            assert!(
                tool_with(dir.path(), &args, Some(&store)).is_err(),
                "{args}"
            );
        }
        assert!(!store.exists(), "the trust store was not written");
        // The chat id every remote tool may carry is not an argument of this tool.
        for args in [json!({"session":"axs_1"}), json!({"action":"list"})] {
            let out = tool_with(dir.path(), &args, Some(&store)).unwrap();
            assert_eq!(out["count"], json!(1));
            assert!(out.get("changed").is_none());
        }
        assert!(!writes(&json!({})) && !writes(&json!({"action":"list"})));
        assert!(writes(&json!({"action":"trust"})) && writes(&json!({"action":"untrust"})));
    }

    #[test]
    fn a_plugin_is_trusted_and_untrusted_by_name_without_naming_the_machine() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("trust.json");
        plugin(
            dir.path(),
            "proto",
            "name = \"proto\"\nextensions = [\".proto\"]\ncommand = \"/opt/tools/extract\"\n",
        );
        plugin(
            dir.path(),
            "shader",
            "name = \"shader\"\nwasm = \"s.wasm\"\n",
        );

        let out = tool_with(
            dir.path(),
            &json!({"action":"trust","name":"proto","session":"axs_1"}),
            Some(&store),
        )
        .unwrap();
        assert_eq!(out["text"], "Trusted proto");
        assert_eq!(out["changed"], "proto");
        assert_eq!(out["trustedCount"], json!(1));
        assert_eq!(out["plugins"][0]["trusted"], json!(true));
        assert_eq!(
            out["plugins"][1]["trusted"],
            json!(false),
            "only the named one"
        );
        let whole = out.to_string();
        for hidden in ["/opt/tools", "s.wasm", dir.path().to_str().unwrap()] {
            assert!(!whole.contains(hidden), "{hidden} in {whole}");
        }

        // Trust holds for the files as they were: a change ends it.
        std::fs::write(dir.path().join(".ax/plugins/proto/extra.sh"), "echo hi").unwrap();
        let out = tool_with(dir.path(), &json!({}), Some(&store)).unwrap();
        assert_eq!(out["trustedCount"], json!(0));
        tool_with(
            dir.path(),
            &json!({"action":"trust","name":"proto"}),
            Some(&store),
        )
        .unwrap();

        let out = tool_with(
            dir.path(),
            &json!({"action":"untrust","name":"proto"}),
            Some(&store),
        )
        .unwrap();
        assert_eq!(out["text"], "Untrusted proto");
        assert_eq!(out["trustedCount"], json!(0));
        // Untrusting what is not trusted is not an error.
        tool_with(
            dir.path(),
            &json!({"action":"untrust","name":"shader"}),
            Some(&store),
        )
        .unwrap();
    }

    #[test]
    fn trust_needs_a_store_and_one_plugin_of_that_name() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("trust.json");
        plugin(dir.path(), "a", "name = \"twin\"\ncommand = \"x\"\n");
        assert_eq!(
            tool_with(dir.path(), &json!({"action":"trust","name":"twin"}), None).unwrap_err(),
            "This machine has no home folder to keep plugin trust in"
        );
        plugin(dir.path(), "b", "name = \"twin\"\ncommand = \"y\"\n");
        let err = tool_with(
            dir.path(),
            &json!({"action":"trust","name":"twin"}),
            Some(&store),
        )
        .unwrap_err();
        assert!(err.starts_with("Two plugins"), "{err}");
        assert!(!store.exists());
    }
}

//! `ax_plugins` on the remote server: the extractor plugins of the project of
//! the connection and whether each may run
//! (docs/specs/remote-admin-settings-rest/SPEC-F.md).
//!
//! Read-only. A plugin is trusted on the machine itself; nothing here changes
//! that. An answer names no command line, module file or path: those describe
//! the server machine.

use std::path::Path;

use serde_json::{json, Value};

pub fn definition() -> Value {
    json!({
        "name": "ax_plugins",
        "description": "Remote MCP only. Lists the extractor plugins of this project: name, file extensions, kind (process or wasm) and whether each is trusted to run. Read-only: a plugin is trusted on the machine itself with the CLI.",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
    })
}

/// Runs `ax_plugins` for the project at `root` against the trust store of
/// this machine.
pub fn tool(root: &Path, args: &Value) -> Result<Value, String> {
    tool_with(root, args, ax_plugins::trust_store_path().as_deref())
}

fn tool_with(root: &Path, args: &Value, store: Option<&Path>) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    // The server adds a chat id to every tool; it means nothing here.
    if arguments.keys().any(|key| key != "session") {
        return Err("ax_plugins takes no arguments: it only lists".into());
    }
    let plugins: Vec<Value> = ax_plugins::discover_plugins(root)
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
    let text = match plugins.len() {
        0 => "No plugins in this project".to_string(),
        count => format!("{count} plugins, {trusted} trusted to run"),
    };
    Ok(json!({
        "text": text,
        "count": plugins.len(),
        "trustedCount": trusted,
        "plugins": plugins,
    }))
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
    fn it_takes_no_argument_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("trust.json");
        plugin(dir.path(), "proto", "name = \"proto\"\ncommand = \"x\"\n");
        for args in [
            json!({"action":"trust"}),
            json!({"name":"proto"}),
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
        let out = tool_with(dir.path(), &json!({"session":"axs_1"}), Some(&store)).unwrap();
        assert_eq!(out["count"], json!(1));
    }
}

//! `ax intelligence` — the optional intelligence layer. Prints the same JSON
//! as the `ax_intelligence` MCP tool with `--json`, readable text otherwise.

use std::io::{IsTerminal, Read};

use ax_db::Database;
use ax_intelligence::credentials::{CredentialScope, Credentials, Secret};
use ax_intelligence::dispatch;
use serde_json::{json, Map, Value};

/// `--set key=value`: the value is JSON when it parses as JSON, else text.
fn arguments(sets: &[String], input: Option<&str>) -> Result<Value, String> {
    let mut args = match input {
        None => Map::new(),
        Some(source) => {
            let text = if source == "-" {
                let mut text = String::new();
                std::io::stdin()
                    .read_to_string(&mut text)
                    .map_err(|error| format!("standard input: {error}"))?;
                text
            } else {
                std::fs::read_to_string(source).map_err(|error| format!("{source}: {error}"))?
            };
            match serde_json::from_str::<Value>(&text) {
                Ok(Value::Object(map)) => map,
                Ok(_) => return Err("--input must hold a JSON object".into()),
                Err(error) => return Err(format!("--input is not valid JSON: {error}")),
            }
        }
    };
    for pair in sets {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| format!("--set needs KEY=VALUE, got `{pair}`"))?;
        let value = serde_json::from_str::<Value>(value)
            .unwrap_or_else(|_| Value::String(value.to_string()));
        args.insert(key.to_string(), value);
    }
    Ok(Value::Object(args))
}

/// Readable form: one `key: value` line per leaf, nested keys indented.
fn readable(value: &Value, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                match child {
                    Value::Object(inner) if !inner.is_empty() => {
                        out.push_str(&format!("{pad}{key}:\n"));
                        readable(child, indent + 1, out);
                    }
                    Value::Array(items)
                        if items.iter().any(|item| item.is_object() || item.is_array()) =>
                    {
                        out.push_str(&format!("{pad}{key}:\n"));
                        for item in items {
                            out.push_str(&format!("{pad}  -\n"));
                            readable(item, indent + 2, out);
                        }
                    }
                    Value::Array(items) => {
                        let line: Vec<String> = items.iter().map(scalar).collect();
                        out.push_str(&format!(
                            "{pad}{key}: {}\n",
                            if line.is_empty() {
                                "none".into()
                            } else {
                                line.join(", ")
                            }
                        ));
                    }
                    other => out.push_str(&format!("{pad}{key}: {}\n", scalar(other))),
                }
            }
        }
        other => out.push_str(&format!("{pad}{}\n", scalar(other))),
    }
}

fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "none".into(),
        Value::Object(map) if map.is_empty() => "none".into(),
        other => other.to_string(),
    }
}

/// `credential set NAME`: the value comes from standard input, never from an
/// argument, and goes to the OS credential store. Prints the name and a mask.
fn credential_set(name: &str, project: Option<&str>, json_output: bool) -> Result<(), String> {
    let value = if std::io::stdin().is_terminal() {
        dialoguer::Password::new()
            .with_prompt(format!("Value for credential `{name}` (not shown)"))
            .interact()
            .map_err(|error| error.to_string())?
    } else {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|error| format!("standard input: {error}"))?;
        text.trim().to_string()
    };
    let secret = Secret::new(value);
    let store = dispatch::default_store();
    let no_env = |_: &str| None;
    let credentials = Credentials {
        store: store.as_ref(),
        env: &no_env,
        project_root: None,
        project_id: None,
    };
    let scope = match project {
        Some(project) => CredentialScope::Project(project),
        None => CredentialScope::User,
    };
    let mask = credentials
        .set(name, scope, &secret)
        .map_err(|error| dispatch::error_json(&error).to_string())?;
    let answer = json!({ "name": name, "stored": true, "value": mask, "reference": format!("keychain:{name}") });
    print(&answer, json_output);
    Ok(())
}

fn print(value: &Value, json_output: bool) {
    if json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
        );
    } else {
        let mut out = String::new();
        readable(value, 0, &mut out);
        print!("{out}");
    }
}

pub async fn run(
    path: Option<String>,
    words: Vec<String>,
    sets: Vec<String>,
    input: Option<String>,
    json_output: bool,
) -> Result<(), String> {
    if words.is_empty() {
        return Err(
            "name an action, for example `ax intelligence status`; see `ax intelligence --help`"
                .into(),
        );
    }
    let root = super::neural::project_root(path)?;
    let args = arguments(&sets, input.as_deref())?;
    if words.len() >= 2 && words[0] == "credential" && words[1] == "set" {
        let name = words
            .get(2)
            .cloned()
            .or_else(|| args.get("name").and_then(Value::as_str).map(str::to_string));
        let Some(name) = name else {
            return Err(
                "credential set needs a name: `ax intelligence credential set NAME`".into(),
            );
        };
        return credential_set(
            &name,
            args.get("project").and_then(Value::as_str),
            json_output,
        );
    }
    let action = words.join("_").replace('-', "_");
    let db_path = root.join(".ax").join("ax.db");
    let db = if db_path.is_file() {
        Some(
            Database::open(&db_path)
                .await
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    match dispatch::handle_for_root(&root, &action, &args, db.as_ref().map(Database::pool)).await {
        Ok(value) => {
            print(&value, json_output);
            Ok(())
        }
        Err(error) => {
            // With --json the error body goes to standard output, as the tool
            // returns it. Either way the caller prints the message and exits 1.
            if json_output {
                println!("{error}");
            }
            let message = serde_json::from_str::<Value>(&error)
                .ok()
                .and_then(|body| {
                    Some(format!(
                        "{} ({})",
                        body["error"]["message"].as_str()?,
                        body["error"]["code"].as_str()?
                    ))
                })
                .unwrap_or(error);
            Err(message)
        }
    }
}

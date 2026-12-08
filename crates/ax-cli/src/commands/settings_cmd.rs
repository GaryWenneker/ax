//! `ax settings`: the project and machine settings, the optional modules
//! included. The same engine as the `ax_settings` MCP tool, so a project
//! without MCP can switch Agent orchestration on and off. It calls the
//! engine as the CLI ([`Origin::Cli`]), the only origin that may change the
//! machine-wide learned memory and training switches (OD-36); the remote
//! admin grant may only restrict them per project.

use crate::commands::resolve_project_root;
use ax_mcp::settings_tool::Origin;
use serde_json::{json, Map, Value};

/// `ax settings get`: every setting with its value, scope and group.
pub async fn run_get(json_out: bool) -> Result<(), String> {
    let root = resolve_project_root(None);
    let out = ax_mcp::settings_tool::settings_tool(&root, &json!({ "action": "get" }), Origin::Cli)
        .await?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    print_settings(&out);
    Ok(())
}

/// `ax settings set KEY=VALUE ...`: a value that parses as JSON (`true`, `3`,
/// `null`, `"text"`) is that value; anything else is text. Nothing is saved
/// when one value is refused.
pub async fn run_set(pairs: &[String], json_out: bool) -> Result<(), String> {
    if pairs.is_empty() {
        return Err("name at least one KEY=VALUE".into());
    }
    let mut values = Map::new();
    for pair in pairs {
        let (key, raw) = pair
            .split_once('=')
            .ok_or_else(|| format!("{pair}: use KEY=VALUE"))?;
        let value = serde_json::from_str::<Value>(raw).unwrap_or_else(|_| json!(raw));
        values.insert(key.trim().to_string(), value);
    }
    let root = resolve_project_root(None);
    let out = ax_mcp::settings_tool::settings_tool(
        &root,
        &json!({ "action": "set", "values": Value::Object(values) }),
        Origin::Cli,
    )
    .await?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!("{}", out["text"].as_str().unwrap_or("Saved"));
    print_module(&out);
    Ok(())
}

fn print_settings(out: &Value) {
    let empty = Vec::new();
    let mut group = "";
    for def in out["schema"].as_array().unwrap_or(&empty) {
        let key = def["key"].as_str().unwrap_or_default();
        let this_group = def["group"].as_str().unwrap_or_default();
        if this_group != group {
            group = this_group;
            println!("\n[{group}]");
        }
        let scope = if def["scope"] == "machine" {
            "  (whole machine)"
        } else {
            ""
        };
        println!("{key} = {}{scope}", out["settings"][key]);
    }
    println!();
    print_module(out);
}

fn print_module(out: &Value) {
    print_learned(out);
    let module = &out["status"]["modules"]["orchestration"];
    if module.is_null() {
        return;
    }
    match module["enabled"].as_bool() {
        Some(true) => println!("Agent orchestration is on for this project."),
        _ => println!(
            "Agent orchestration is off: {}.",
            module["reason"].as_str().unwrap_or("switched off")
        ),
    }
    for note in module["notes"].as_array().into_iter().flatten() {
        println!("  ignored: {}", note.as_str().unwrap_or_default());
    }
}

/// Learned memory and training as their gate code reads them.
fn print_learned(out: &Value) {
    let module = &out["status"]["modules"]["learnedMemory"];
    if module.is_null() {
        return;
    }
    match module["enabled"].as_bool() {
        Some(true) => println!("Learned memory is on for this project."),
        _ => println!(
            "Learned memory is off: {}.",
            module["reason"].as_str().unwrap_or("switched off")
        ),
    }
    match module["training"]["enabled"].as_bool() {
        Some(true) => println!("Training is on for this project."),
        _ => println!(
            "Training is off: {}.",
            module["training"]["reason"]
                .as_str()
                .unwrap_or("switched off")
        ),
    }
    for warning in module["warnings"].as_array().into_iter().flatten() {
        println!("  warning: {}", warning.as_str().unwrap_or_default());
    }
}

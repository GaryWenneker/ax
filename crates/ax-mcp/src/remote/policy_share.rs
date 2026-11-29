//! `ax_policy_share` on the remote server: sharing rules, skills and memories
//! of the project through OneDrive or a git repository, and the Microsoft
//! sign-in that OneDrive needs
//! (docs/specs/remote-admin-settings-rest/SPEC-K.md).
//!
//! The Command Center lets only the browser on the machine change the
//! Microsoft sign-in. By the owner's decision the project admin grant may do
//! it here; every change is audited.

use std::path::Path;

use ax_share::{ShareConfig, SyncDirection};
use serde_json::{json, Value};

/// One row for the audit table. Never a token or a device code.
pub struct Audit {
    pub event: &'static str,
    pub details: Value,
}

pub fn definition() -> Value {
    json!({
        "name": "ax_policy_share",
        "description": "Remote MCP only. Sharing the rules, skills and memories of this project with other machines through OneDrive or a git repository. status (default) returns the share settings (never a token), the last sync and the Microsoft sign-in state. set_config saves the settings; a token in github.token is stored in the credential store of the server and never returned. sync runs a pull, push or both. For OneDrive: ms_start begins a Microsoft device sign-in and returns the code to enter at Microsoft; ms_poll checks whether it finished; ms_set_client saves the application id; ms_sign_out removes the stored sign-in. The Microsoft sign-in belongs to the server machine and is used for every project on it.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["status", "set_config", "sync", "ms_start", "ms_poll", "ms_set_client", "ms_sign_out"], "description": "Default status" },
                "config": { "type": "object", "description": "For set_config: the share settings, in the shape status returns them" },
                "direction": { "type": "string", "enum": ["pull", "push", "both"], "description": "For sync. Default pull" },
                "client_id": { "type": "string", "description": "For ms_set_client: the Microsoft application (client) id" }
            },
            "additionalProperties": false
        }
    })
}

/// `message` without the project folder.
fn scrub(message: &str, root: &Path) -> String {
    let folder = root.display().to_string();
    if folder.is_empty() {
        return message.to_string();
    }
    message
        .replace(&format!("{folder}/"), "")
        .replace(&folder, ".")
}

fn status(root: &Path) -> Result<Value, String> {
    let config =
        serde_json::to_value(ax_share::share_config_for_api(root)).map_err(|e| e.to_string())?;
    let sync =
        serde_json::to_value(ax_share::share_status_for_api(root)).map_err(|e| e.to_string())?;
    let microsoft =
        serde_json::to_value(ax_share::microsoft_auth_status()).map_err(|e| e.to_string())?;
    Ok(json!({ "config": config, "sync": sync, "microsoft": microsoft }))
}

fn direction(args: &Value) -> Result<(SyncDirection, &'static str), String> {
    match args.get("direction") {
        None => Ok((SyncDirection::Pull, "pull")),
        Some(Value::String(name)) => match name.as_str() {
            "pull" => Ok((SyncDirection::Pull, "pull")),
            "push" => Ok((SyncDirection::Push, "push")),
            "both" => Ok((SyncDirection::Both, "both")),
            _ => Err("direction must be pull, push or both".into()),
        },
        Some(_) => Err("direction must be pull, push or both".into()),
    }
}

/// Runs `ax_policy_share` for the project at `root`. `pool` is the project
/// database, opened for writing.
pub async fn tool(
    root: &Path,
    pool: &sqlx::SqlitePool,
    args: &Value,
    audit: &mut Vec<Audit>,
) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    if let Some(extra) = arguments.keys().find(|key| {
        !matches!(
            key.as_str(),
            "action" | "config" | "direction" | "client_id" | "session"
        )
    }) {
        return Err(format!("unknown argument {extra:?}"));
    }
    let with_text = |mut value: Value, text: &str| {
        value["text"] = json!(text);
        value
    };
    match args.get("action").and_then(Value::as_str).unwrap_or("status") {
        "status" => {
            let folder = root.to_path_buf();
            let value = tokio::task::spawn_blocking(move || status(&folder))
                .await
                .map_err(|_| "The share settings could not be read".to_string())??;
            Ok(with_text(value, "Share settings"))
        }
        "set_config" => {
            let config: ShareConfig = match args.get("config") {
                Some(value @ Value::Object(_)) => serde_json::from_value(value.clone())
                    .map_err(|e| format!("config is not a valid share configuration: {e}"))?,
                _ => return Err("config is required".into()),
            };
            let token_given = !config.github.token.is_empty();
            let token_cleared = config.github.clear_token;
            let folder = root.to_path_buf();
            let value = tokio::task::spawn_blocking(move || {
                ax_share::write_project_share_config(&folder, &config)?;
                status(&folder)
            })
            .await
            .map_err(|_| "The share settings could not be saved".to_string())?
            .map_err(|e| scrub(&e, root))?;
            audit.push(Audit {
                event: "policy_share.config_changed",
                details: json!({
                    "provider": value["config"]["provider"],
                    "tokenGiven": token_given,
                    "tokenCleared": token_cleared,
                }),
            });
            Ok(with_text(value, "Share settings saved"))
        }
        "sync" => {
            let (direction, name) = direction(args)?;
            let folder = root.to_path_buf();
            let pool = pool.clone();
            // A sync reads the credential store and runs git: blocking work.
            let runtime = tokio::runtime::Handle::current();
            let outcome = tokio::task::spawn_blocking(move || {
                runtime
                    .block_on(ax_share::run_sync(&folder, &pool, direction))
                    .map(|run| run.status)
                    .inspect_err(|problem| {
                        let mut status = ax_share::share_status_for_api(&folder);
                        status.last_error = Some(problem.clone());
                        let _ = ax_share::save_share_status(&folder, &status);
                    })
            })
            .await
            .map_err(|_| "The sync stopped unexpectedly".to_string())?;
            let synced = outcome.map_err(|e| scrub(&e, root))?;
            audit.push(Audit {
                event: "policy_share.synced",
                details: json!({
                    "direction": name,
                    "rulesAdded": synced.rules_added,
                    "skillsAdded": synced.skills_added,
                    "pending": synced.rules_pending + synced.skills_pending,
                }),
            });
            let mut value = json!({ "sync": synced });
            scrub_strings(&mut value, root);
            Ok(with_text(value, &format!("Sync ({name}) finished")))
        }
        "ms_start" => {
            let start = ax_share::start_device_flow().await?;
            audit.push(Audit {
                event: "policy_share.microsoft_sign_in_started",
                details: json!({}),
            });
            let mut value = serde_json::to_value(&start).map_err(|e| e.to_string())?;
            // The device code is what the server polls with; only the code a
            // person types at Microsoft leaves the server.
            if let Some(device) = value.as_object_mut() {
                device.remove("deviceCode");
                device.remove("device_code");
            }
            Ok(with_text(json!({ "device": value }), "Enter the code at Microsoft to sign the server in"))
        }
        "ms_poll" => {
            let complete = ax_share::poll_device_flow_once().await?.is_some();
            if complete {
                audit.push(Audit {
                    event: "policy_share.microsoft_signed_in",
                    details: json!({}),
                });
            }
            let microsoft = serde_json::to_value(ax_share::microsoft_auth_status()).map_err(|e| e.to_string())?;
            Ok(with_text(
                json!({ "complete": complete, "microsoft": microsoft }),
                if complete { "The server is signed in at Microsoft" } else { "Waiting for the sign-in at Microsoft" },
            ))
        }
        "ms_set_client" => {
            let client_id = args
                .get("client_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or("client_id is required")?;
            // Sign-in reads AX_MS_CLIENT_ID before the config file, so a
            // saved id would have no effect while the variable is set.
            if std::env::var("AX_MS_CLIENT_ID").is_ok_and(|value| !value.trim().is_empty()) {
                return Err("AX_MS_CLIENT_ID is set in the server's environment and overrides a saved client id; change or unset it and restart the server".into());
            }
            ax_share::write_ms_client_id_to_config(client_id)?;
            audit.push(Audit {
                event: "policy_share.microsoft_client_changed",
                details: json!({}),
            });
            let microsoft = serde_json::to_value(ax_share::microsoft_auth_status()).map_err(|e| e.to_string())?;
            Ok(with_text(json!({ "microsoft": microsoft }), "Microsoft application id saved"))
        }
        "ms_sign_out" => {
            tokio::task::spawn_blocking(ax_share::microsoft_clear_tokens)
                .await
                .map_err(|_| "The sign-out stopped unexpectedly".to_string())??;
            audit.push(Audit {
                event: "policy_share.microsoft_signed_out",
                details: json!({}),
            });
            let microsoft = serde_json::to_value(ax_share::microsoft_auth_status()).map_err(|e| e.to_string())?;
            Ok(with_text(json!({ "microsoft": microsoft }), "The server is signed out at Microsoft"))
        }
        other => Err(format!(
            "unknown action {other:?}: use status, set_config, sync, ms_start, ms_poll, ms_set_client or ms_sign_out"
        )),
    }
}

/// Removes the project folder from every text in `value`.
fn scrub_strings(value: &mut Value, root: &Path) {
    match value {
        Value::String(text) => *text = scrub(text, root),
        Value::Array(items) => items.iter_mut().for_each(|item| scrub_strings(item, root)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|item| scrub_strings(item, root)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direction_is_one_of_three_and_pull_by_default() {
        assert_eq!(direction(&json!({})).unwrap().1, "pull");
        for name in ["pull", "push", "both"] {
            assert_eq!(direction(&json!({ "direction": name })).unwrap().1, name);
        }
        for odd in [json!("sideways"), json!(1), Value::Null] {
            assert!(direction(&json!({ "direction": odd })).is_err());
        }
    }

    #[test]
    fn the_definition_names_every_action_and_says_whose_sign_in_it_is() {
        let tool = definition();
        assert_eq!(
            tool["inputSchema"]["properties"]["action"]["enum"],
            json!([
                "status",
                "set_config",
                "sync",
                "ms_start",
                "ms_poll",
                "ms_set_client",
                "ms_sign_out"
            ])
        );
        assert!(tool["description"]
            .as_str()
            .unwrap()
            .contains("belongs to the server machine"));
    }

    #[test]
    fn a_server_path_is_removed_from_a_message() {
        let root = Path::new("/srv/projects/demo");
        assert_eq!(
            scrub("cannot read /srv/projects/demo/.ax/share.json", root),
            "cannot read .ax/share.json"
        );
        let mut value = json!({"sync": {"lastError": "git failed in /srv/projects/demo"}});
        scrub_strings(&mut value, root);
        assert_eq!(value["sync"]["lastError"], "git failed in .");
    }
}

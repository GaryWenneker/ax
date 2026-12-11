//! `ax_neural_model`: the local embedding model for semantic search, for agents and AX Admin.
//! The same code path as `ax model` (ax_neural::semantic). A pull runs in the background and
//! returns at once; `progress` reads how far it is.

use ax_neural::semantic::{self, download};
use serde_json::{json, Value};

/// Actions that change files or the active model. The rest only read.
pub const WRITE_ACTIONS: &[&str] = &["pull", "from_folder", "use", "off", "remove"];

/// Whether this call changes something (a download, an import, the active model).
pub fn writes(args: &Value) -> bool {
    args.get("action")
        .and_then(Value::as_str)
        .is_some_and(|action| WRITE_ACTIONS.contains(&action))
}

fn id_arg(args: &Value) -> String {
    args.get("id")
        .or_else(|| args.get("model"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| semantic::recommended().id.to_string())
}

fn with_text(mut value: Value, text: String) -> Value {
    if let Some(map) = value.as_object_mut() {
        map.insert("inject".into(), json!(text));
    }
    value
}

pub async fn handle(args: &Value) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("status");
    match action {
        "list" => {
            let value = semantic::list_json();
            let lines: Vec<String> = value["models"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|m| {
                    format!(
                        "- {}{}: {} MB, {}, {}{}",
                        m["id"].as_str().unwrap_or(""),
                        if m["recommended"] == true { " (recommended)" } else { "" },
                        m["sizeBytes"].as_u64().unwrap_or(0) / 1_000_000,
                        m["license"].as_str().unwrap_or(""),
                        m["languages"].as_str().unwrap_or(""),
                        if m["active"] == true {
                            ", on"
                        } else if m["installed"] == true {
                            ", installed"
                        } else {
                            ""
                        }
                    )
                })
                .collect();
            Ok(with_text(value, lines.join("\n")))
        }
        "check" => {
            let value = download::check(&id_arg(args)).await?;
            let lines: Vec<String> = value["sources"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| {
                    if s["reachable"] == true {
                        format!("{} reachable", s["source"].as_str().unwrap_or(""))
                    } else {
                        format!(
                            "{} blocked: {}",
                            s["source"].as_str().unwrap_or(""),
                            s["error"].as_str().unwrap_or("")
                        )
                    }
                })
                .collect();
            Ok(with_text(value, lines.join("\n")))
        }
        "pull" => {
            let use_after = args.get("use").and_then(Value::as_bool).unwrap_or(false);
            let progress = download::start_pull(&id_arg(args), use_after)?;
            let text = format!(
                "Downloading {} in the background; ask action=progress for how far it is.",
                progress.model
            );
            Ok(with_text(
                json!({ "started": true, "progress": progress }),
                text,
            ))
        }
        "progress" => {
            let id = id_arg(args);
            let spec = semantic::spec(&id)?;
            let value = match download::progress(spec.id) {
                Some(p) => json!({
                    "progress": p,
                    "percent": p.percent(),
                    "installed": semantic::installed(spec.id).is_some(),
                }),
                None => json!({
                    "progress": Value::Null,
                    "installed": semantic::installed(spec.id).is_some(),
                }),
            };
            let text = match value["progress"]["phase"].as_str() {
                Some(phase) => format!("{}: {phase} {}%", spec.id, value["percent"]),
                None => format!("{}: no download in this process", spec.id),
            };
            Ok(with_text(value, text))
        }
        "from_folder" => {
            let id = id_arg(args);
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .filter(|p| !p.trim().is_empty())
                .ok_or("path required: the folder that holds the model files")?
                .trim()
                .to_string();
            let use_after = args.get("use").and_then(Value::as_bool).unwrap_or(false);
            let manifest = tokio::task::spawn_blocking(move || {
                semantic::import_from_folder(&id, std::path::Path::new(&path))
            })
            .await
            .map_err(|e| e.to_string())??;
            if use_after {
                semantic::use_model(&manifest.id)?;
            }
            let text = format!(
                "Installed {} from the folder (SHA-256 checked){}.",
                manifest.id,
                if use_after { "; semantic search is on" } else { "" }
            );
            Ok(with_text(json!({ "installed": manifest }), text))
        }
        "use" => {
            let spec = semantic::use_model(&id_arg(args))?;
            Ok(with_text(
                semantic::status_json(),
                format!("Semantic search is on with {}.", spec.name),
            ))
        }
        "off" => {
            semantic::turn_off()?;
            Ok(with_text(
                semantic::status_json(),
                "Semantic search is off.".into(),
            ))
        }
        "remove" => {
            let id = id_arg(args);
            let removed = semantic::remove(&id)?;
            Ok(with_text(
                json!({ "removed": removed, "id": id }),
                if removed {
                    format!("Removed {id}.")
                } else {
                    format!("{id} was not installed.")
                },
            ))
        }
        "status" => {
            let value = semantic::status_json();
            let text = match value["state"].as_str() {
                Some("on") => format!(
                    "Semantic search is on ({}).",
                    value["modelName"].as_str().unwrap_or("")
                ),
                Some("downloading") => "A model is downloading.".to_string(),
                _ => "Semantic search is off; recall is lexical.".to_string(),
            };
            Ok(with_text(value, text))
        }
        other => Err(format!(
            "unknown action '{other}'; use list, check, pull, progress, from_folder, use, off, remove or status"
        )),
    }
}

/// `ax_recall` with a model on: memories found by meaning join the lexical result.
pub async fn fuse_recall(
    pool: &sqlx::SqlitePool,
    request: &ax_memory::SearchRequest,
    filter: &ax_memory::MemoryFilter,
    matches: &mut Vec<ax_memory::MemoryMatch>,
    limit: usize,
) {
    semantic::memory::fuse_recall(pool, request, filter, matches, limit).await;
}

/// The tool schema; `tool_schemas.rs` adds it to the list.
pub fn schema() -> Value {
    json!({
        "name": "ax_neural_model",
        "description": "The local embedding model for semantic search; on the command line `ax model`. action=list (catalogue with size, languages, license, recommended, installed, active), check (can GitHub and the Hugging Face fallback be reached), pull (download in the background, SHA-256 checked; returns at once), progress (bytes, total, phase downloading/verifying/done/failed, error), from_folder (path: copy the files from a local folder, our or upstream names), use (turn semantic search on with an installed model), off, remove, status. With a model on, ax_recall and ax_neural_search also rank memories by meaning, across languages (CLI: ax neural search, ax recall).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["list", "check", "pull", "progress", "from_folder", "use", "off", "remove", "status"],
                    "default": "status"
                },
                "id": { "type": "string", "description": "Model id; defaults to the recommended model (multilingual-e5-small)." },
                "path": { "type": "string", "description": "from_folder: the folder that holds the model files." },
                "use": { "type": "boolean", "description": "pull / from_folder: turn semantic search on when the model is in place." }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_actions_are_the_changing_ones() {
        for action in ["pull", "from_folder", "use", "off", "remove"] {
            assert!(writes(&json!({ "action": action })), "{action}");
        }
        for action in ["list", "check", "progress", "status"] {
            assert!(!writes(&json!({ "action": action })), "{action}");
        }
        assert!(!writes(&json!({})));
        assert_eq!(schema()["name"], "ax_neural_model");
    }

    #[tokio::test]
    async fn unknown_action_and_unknown_model_fail_clearly() {
        let err = handle(&json!({ "action": "zap" })).await.unwrap_err();
        assert!(err.contains("unknown action"));
        let err = handle(&json!({ "action": "progress", "id": "nope" }))
            .await
            .unwrap_err();
        assert!(err.contains("unknown model"));
        let list = handle(&json!({ "action": "list" })).await.unwrap();
        assert_eq!(list["models"].as_array().unwrap().len(), 2);
    }
}

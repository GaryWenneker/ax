//! `ax_delivery`: what a turn delivered, read back as it was stored.

use std::path::PathBuf;

use ax_core::Ax;
use base64::Engine as _;
use serde_json::{json, Value};

fn text<'a>(params: &'a Value, keys: &[&str]) -> Result<&'a str, String> {
    keys.iter()
        .find_map(|key| params.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{} required", keys[0]))
}

fn optional<'a>(params: &'a Value, keys: &[&str]) -> Option<&'a str> {
    text(params, keys).ok()
}

pub(crate) async fn tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("manifest");
    let session = text(&params, &["fromSession", "sessionId", "session_id"])?;
    let turn = text(&params, &["turnId", "turn_id", "turn"])?;
    let pool = ax.db_pool();
    match action {
        "manifest" => {
            let manifest = ax_usage::delivery::manifest(pool, session, turn).await?;
            let inject = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
            Ok(json!({ "manifest": manifest, "inject": inject }))
        }
        "artifact" => {
            let role = text(&params, &["role"])?;
            let index = match params.get("index") {
                None | Some(Value::Null) => 0,
                Some(Value::Number(n)) => n.as_u64().ok_or("index must be 0 or more")? as usize,
                Some(Value::String(s)) => s
                    .trim()
                    .parse()
                    .map_err(|_| "index must be 0 or more".to_string())?,
                Some(_) => return Err("index must be a number".into()),
            };
            let (entry, bytes) = ax_usage::delivery::artifact_bytes(
                pool,
                session,
                turn,
                role,
                index,
                optional(&params, &["sha256"]),
            )
            .await?;
            let content = base64::engine::general_purpose::STANDARD.encode(&bytes);
            let inject = match optional(&params, &["encoding"]).unwrap_or("text") {
                "base64" => content.clone(),
                "text" => String::from_utf8(bytes).map_err(|_| {
                    "the artifact is not UTF-8 text; ask for it with encoding base64".to_string()
                })?,
                other => return Err(format!("unknown encoding '{other}' (text or base64)")),
            };
            Ok(
                json!({ "artifact": entry, "content": content, "contentEncoding": "base64", "inject": inject }),
            )
        }
        "replay" => {
            let destination = PathBuf::from(text(&params, &["destination"])?);
            if !destination.is_absolute() {
                return Err("destination must be an absolute path".into());
            }
            let root = ax.project_root().to_path_buf();
            let done = ax_usage::delivery::replay(
                &root,
                pool,
                session,
                turn,
                optional(&params, &["baseCommit", "base_commit"]),
                optional(&params, &["finalCommit", "final_commit"]),
                &destination,
            )
            .await?;
            let inject = format!(
                "{} the delivery of turn {turn}\n  destination: {}\n  base commit: {}\n  final commit: {}\n  stored files placed: {}\n  tree: {} (verified)",
                if done["alreadyRebuilt"] == true {
                    "Already rebuilt, nothing written:"
                } else {
                    "Rebuilt"
                },
                done["destination"].as_str().unwrap_or_default(),
                done["baseCommit"].as_str().unwrap_or_default(),
                done["finalCommit"].as_str().unwrap_or_default(),
                done["files"],
                done["finalTree"].as_str().unwrap_or_default(),
            );
            let mut done = done;
            done["inject"] = json!(inject);
            Ok(done)
        }
        other => Err(format!(
            "unknown action '{other}' (manifest, artifact or replay)"
        )),
    }
}

/// Bytes of a standard base64 text, as `ax_delivery artifact` returns them.
pub fn decode_base64(text: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|e| format!("not base64: {e}"))
}

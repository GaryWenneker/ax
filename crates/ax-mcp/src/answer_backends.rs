//! `ax_answer` actions for the answer backend of this machine: `backends` (what is
//! installed and signed in, with install help), `backend` {backend: local|claude|copilot|
//! codex|cursor} to choose, and `test` {backend} for a tiny real probe ("Say OK").
//! No API key is ever asked for, passed or stored: the vendor CLIs use their own login.

use ax_neural::semantic::cli_backend::{self, Vendor};
use serde_json::{json, Value};

/// The note Settings shows next to the choice.
pub const NOTE: &str = "A vendor CLI uses the login you made with that CLI; ax never uses an API key. ax sends the evidence it gathered for a question (chats, commits, memories, code snippets) to that vendor. A work Copilot falls under your employer's policy.";

fn backend_arg(args: &Value) -> Result<String, String> {
    args.get("backend")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "backend required: local, claude, copilot, codex or cursor".to_string())
}

pub async fn handle(action: &str, args: &Value) -> Result<Value, String> {
    match action {
        "backends" => {
            let mut v = tokio::task::spawn_blocking(cli_backend::overview)
                .await
                .map_err(|e| e.to_string())?;
            v["note"] = json!(NOTE);
            v["localAvailable"] = json!(ax_neural::semantic::answer_model::available().is_some());
            let chosen = v["chosen"].as_str().unwrap_or("local").to_string();
            v["text"] = json!(format!("Answers come from {}.", label_of(&chosen)));
            Ok(v)
        }
        "backend" => {
            let id = backend_arg(args)?;
            let chosen = cli_backend::choose(&id)?;
            let id = chosen.map_or("local", Vendor::id);
            Ok(json!({ "chosen": id, "text": format!("Answers now come from {}.", label_of(id)) }))
        }
        "test" => {
            let id = backend_arg(args)?;
            let vendor = Vendor::from_id(&id).ok_or_else(|| format!("unknown backend '{id}'"))?;
            let mut v = tokio::task::spawn_blocking(move || cli_backend::test(vendor))
                .await
                .map_err(|e| e.to_string())?;
            v["text"] = json!(if v["ok"] == true {
                format!(
                    "{} answered \"{}\" in {} ms.",
                    vendor.label(),
                    v["text"].as_str().unwrap_or("").trim(),
                    v["ms"]
                )
            } else {
                format!(
                    "{} failed: {}",
                    vendor.label(),
                    v["error"].as_str().unwrap_or("")
                )
            });
            Ok(v)
        }
        other => Err(format!("unknown backend action '{other}'")),
    }
}

/// `backend` changes this machine's choice and `test` runs a vendor CLI.
pub fn writes(args: &Value) -> bool {
    matches!(
        args.get("action").and_then(Value::as_str),
        Some("backend") | Some("test")
    )
}

fn label_of(id: &str) -> &'static str {
    Vendor::from_id(id).map_or("ax's local model", Vendor::label)
}

//! `ax_policy_review` on the remote server: the rules and skills that were
//! received from a Primary or a policy pack and wait for a decision
//! (docs/specs/remote-admin-settings-rest/SPEC-I.md).
//!
//! Approving makes a text from elsewhere active for every agent of the
//! project, so a decision names the text it was taken on: when the staged
//! item or the active version changed since it was shown, it is refused.

use std::path::Path;

use ax_policy::{PendingItem, PolicyStore};
use serde_json::{json, Value};

/// One row for the audit table. Never the text of a rule or skill.
pub struct Audit {
    pub event: &'static str,
    /// The id of the rule or skill.
    pub id: String,
    pub details: Value,
}

pub fn definition() -> Value {
    json!({
        "name": "ax_policy_review",
        "description": "Remote MCP only. Rules and skills received from a replication Primary or a policy pack wait here until somebody decides. list (default) shows the queue: kind, id, scope, origin and the effect of approving (new, duplicate or replacement). show returns one item with the received text, the active text and the fields that differ. approve makes the received version active; reject removes it. Both need expected_incoming, the received text as show returned it, and approve of a replacement also needs expected_current: a decision on a text that changed since it was shown is refused.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "show", "approve", "reject"], "description": "Default list" },
                "id": { "type": "string", "description": "The id of the rule or the name of the skill" },
                "kind": { "type": "string", "enum": ["rule", "skill"], "description": "Needed when a rule and a skill share an id" },
                "expected_incoming": { "type": "string", "description": "For approve and reject: incomingContent as show returned it" },
                "expected_current": { "type": "string", "description": "For approve of a replacement: currentContent as show returned it" }
            },
            "additionalProperties": false
        }
    })
}

const GONE: &str = "Review item is no longer pending. Refresh the queue.";
const CHANGED: &str = "Policy changed since inspection. Refresh and review it again.";

/// The details of one item without the path of its staged file, which
/// describes the server machine.
async fn details(store: &PolicyStore, item: &PendingItem) -> Result<Value, String> {
    let mut value = ax_policy::pending_details(store, item).await.map_err(|_| {
        "This item could not be read. It may not be a valid rule or skill.".to_string()
    })?;
    if let Some(object) = value.as_object_mut() {
        object.remove("path");
    }
    Ok(value)
}

fn find(root: &Path, id: &str, kind: Option<&str>) -> Result<PendingItem, String> {
    ax_policy::list_pending(root)
        .map_err(|_| "The review queue could not be read".to_string())?
        .into_iter()
        .find(|item| item.id == id && kind.is_none_or(|kind| item.kind == kind))
        .ok_or_else(|| GONE.to_string())
}

async fn queue(store: &PolicyStore, text: String) -> Result<Value, String> {
    let root = store.project_root();
    let report = ax_policy::list_pending_report(root)
        .map_err(|_| "The review queue could not be read".to_string())?;
    let mut items = Vec::with_capacity(report.items.len());
    for item in &report.items {
        let mut value = details(store, item).await?;
        if let Some(object) = value.as_object_mut() {
            // The texts are for `show`: a queue can be long.
            object.remove("incomingContent");
            object.remove("currentContent");
        }
        items.push(value);
    }
    // A staged file that is not a valid rule or skill cannot be decided on,
    // but it must not be invisible either. Its path stays on the server.
    let folder = root.display().to_string();
    let invalid: Vec<Value> = report
        .invalid
        .iter()
        .map(|bad| json!({ "kind": bad.kind, "id": bad.id, "error": bad.error.replace(&folder, "<project>") }))
        .collect();
    let text = if text.is_empty() {
        format!("{} items wait for review", items.len())
    } else {
        text
    };
    Ok(json!({ "text": text, "items": items, "invalid": invalid }))
}

/// Runs `ax_policy_review` for the project at `root`. `pool` is the project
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
            "action" | "id" | "kind" | "expected_incoming" | "expected_current" | "session"
        )
    }) {
        return Err(format!("unknown argument {extra:?}"));
    }
    let store = PolicyStore::new(pool.clone(), root.to_path_buf());
    let action = args.get("action").and_then(Value::as_str).unwrap_or("list");
    if action == "list" {
        return queue(&store, String::new()).await;
    }
    if !matches!(action, "show" | "approve" | "reject") {
        return Err(format!(
            "unknown action {action:?}: use list, show, approve or reject"
        ));
    }
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or("id is required")?;
    let kind = match args.get("kind") {
        None => None,
        Some(Value::String(kind)) if kind == "rule" || kind == "skill" => Some(kind.as_str()),
        Some(_) => return Err("kind must be rule or skill".into()),
    };
    let item = find(root, id, kind)?;
    let shown = details(&store, &item).await?;
    if action == "show" {
        let mut out = shown;
        out["text"] = json!(format!("{} {}", item.kind, item.id));
        return Ok(out);
    }
    // A decision names the text it was taken on.
    let expected = args
        .get("expected_incoming")
        .and_then(Value::as_str)
        .ok_or("expected_incoming is required: decide on the text that show returned")?;
    if shown["incomingContent"].as_str() != Some(expected) {
        return Err(CHANGED.into());
    }
    let approve = action == "approve";
    if approve {
        // Approving replaces what is active, so that must be as it was shown too.
        let current = match args.get("expected_current") {
            None | Some(Value::Null) => None,
            Some(Value::String(current)) => Some(current.as_str()),
            Some(_) => return Err("expected_current must be text".into()),
        };
        if shown["currentContent"].as_str() != current {
            return Err(CHANGED.into());
        }
    }
    let decision = if approve {
        ax_policy::approve_pending_kind(pool, root, &item.id, Some(&item.kind)).await
    } else {
        ax_policy::reject_pending_kind(pool, root, &item.id, Some(&item.kind)).await
    }
    .map_err(|_| {
        "The decision could not be carried out. Refresh the queue and try again.".to_string()
    })?;
    audit.push(Audit {
        event: if approve {
            "policy.review_approved"
        } else {
            "policy.review_rejected"
        },
        id: item.id.clone(),
        details: json!({ "kind": item.kind, "effect": shown["effect"] }),
    });
    let text = format!(
        "{} {} {}",
        item.kind,
        item.id,
        if approve { "approved" } else { "rejected" }
    );
    let mut out = queue(&store, text).await?;
    out["decision"] = json!(decision);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_definition_asks_for_the_text_a_decision_is_taken_on() {
        let tool = definition();
        assert_eq!(tool["name"], "ax_policy_review");
        assert_eq!(
            tool["inputSchema"]["properties"]["action"]["enum"],
            json!(["list", "show", "approve", "reject"])
        );
        let properties = tool["inputSchema"]["properties"].as_object().unwrap();
        assert!(
            properties.contains_key("expected_incoming")
                && properties.contains_key("expected_current")
        );
        assert!(tool["description"]
            .as_str()
            .unwrap()
            .contains("changed since it was shown"));
    }
}

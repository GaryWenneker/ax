//! The short tool definitions that `AX_MCP_TOOLS=lean` lists.
//!
//! The lean catalog lists the same tools as the default one. The eight with the
//! longest definitions come in a short form here: one or two sentences and the
//! arguments of the tool's ordinary use. Every other argument is still accepted;
//! `ax_tool` with `schema: true` returns the full definition, and the tests
//! below hold each short form to it.

use serde_json::{json, Value};

/// The tools the lean catalog lists in a short form.
pub const SHORT_FORMS: &[&str] = &[
    "ax_preflight",
    "ax_guard",
    "ax_session",
    "ax_durable",
    "ax_remember",
    "ax_recall",
    "ax_history",
    "ax_artifact",
];

/// Ends every short description: where the rest of the tool is.
const MORE: &str = " More arguments: ax_tool.";

fn text() -> Value {
    json!({ "type": "string" })
}

fn texts() -> Value {
    json!({ "type": "array", "items": { "type": "string" } })
}

fn chat() -> Value {
    json!({ "type": "string", "description": "Id from <ax_chat>" })
}

fn short(name: &str, description: &str, properties: Value) -> Value {
    json!({
        "name": name,
        "description": format!("{description}{MORE}"),
        "inputSchema": { "type": "object", "properties": properties }
    })
}

/// The short form of `name`, or `None` for a tool that has none.
pub fn short_form(name: &str) -> Option<Value> {
    Some(match name {
        "ax_preflight" => short(
            name,
            "MANDATORY first call each turn, never skip; pass the full user prompt. Returns matched rules, skills and memories.",
            json!({
                "prompt": text(),
                "files": texts(),
                "session": chat(),
                "ctx": { "type": "string", "description": "<ax_ctx> id of your last preflight in this context window; omit after compaction" },
                "known_context": { "type": "string", "description": "The <ax_working_context> hash you already have" },
                "modelJob": text(),
                "choice": { "type": "string", "enum": ["wait", "skip"] }
            }),
        ),
        "ax_guard" => short(
            name,
            "Pre-write guard for CRITICAL policy rules: call with path and operation before Write or Delete.",
            json!({
                "path": text(),
                "operation": { "type": "string", "enum": ["write", "delete"] },
                "content": text()
            }),
        ),
        "ax_session" => short(
            name,
            "This chat's working context: objective, facts, files, symbols, decisions, open questions. Preflight shows it every turn. Default get; add appends, update replaces the sections sent.",
            json!({
                "action": { "type": "string", "enum": ["get", "add", "update", "compact", "clear", "fork", "handoff", "end", "resume", "turn"] },
                "objective": text(),
                "facts": texts(),
                "files": texts(),
                "symbols": texts(),
                "decisions": texts(),
                "open_questions": texts(),
                "session": chat()
            }),
        ),
        "ax_durable" => short(
            name,
            "This chat's durable transcript (append, read, search) and JSON documents (doc_put, doc_get by name).",
            json!({
                "action": { "type": "string", "enum": ["append", "read", "search", "compact", "fork", "handoff", "doc_put", "doc_get", "task_start", "task_checkpoint", "task_resume", "task_finish", "hook"] },
                "kind": text(),
                "body": {},
                "query": text(),
                "name": text(),
                "session": chat()
            }),
        ),
        "ax_remember" => short(
            name,
            "Store a durable decision, fix or convention with a trigger name (triggers). action=confirm with id confirms a candidate.",
            json!({
                "body": text(),
                "triggers": texts(),
                "kind": { "type": "string", "enum": ["decision", "bug_fix", "architecture", "convention", "note"] },
                "files": texts(),
                "topic": text(),
                "action": { "type": "string", "enum": ["confirm", "useful", "wrong", "purge"] },
                "id": text()
            }),
        ),
        "ax_recall" => short(
            name,
            "Fetch a memory by exact cue first (cue); free text (query) is the fallback. depth=archive: old turns and engrams, not injected. id: full body and cues.",
            json!({
                "cue": text(),
                "query": text(),
                "id": text(),
                "depth": { "type": "string", "enum": ["hot", "archive", "backup"] },
                "since": text(),
                "limit": { "type": "number" }
            }),
        ),
        "ax_history" => short(
            name,
            "When did I change X, or what was done in a period? Dated turns, chats and commits, newest first. depth=archive adds old graph changes and logs. id: one turn or commit in full.",
            json!({
                "query": text(),
                "since": text(),
                "until": text(),
                "id": text(),
                "depth": { "type": "string", "enum": ["hot", "archive", "backup"] },
                "limit": { "type": "number" }
            }),
        ),
        "ax_artifact" => short(
            name,
            "Versioned documents (plans, reports) in .ax/artifacts/<slug>/, outside git. create writes v1, update a new version.",
            json!({
                "action": { "type": "string", "enum": ["list", "search", "get", "attachment", "create", "update", "diff", "restore", "delete"] },
                "slug": text(),
                "title": text(),
                "kind": { "type": "string", "enum": ["plan", "report", "overview", "spec", "review", "notes", "document"] },
                "body": text(),
                "query": text()
            }),
        ),
        _ => return None,
    })
}

/// Replaces each listed tool that has a short form with it.
pub(crate) fn shorten(tools: &mut [Value]) {
    for tool in tools.iter_mut() {
        if let Some(short) = tool["name"].as_str().and_then(short_form) {
            *tool = short;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(tool: &Value) -> usize {
        tool.to_string().len()
    }

    /// The JSON types a property of the full definition accepts.
    fn types(prop: &Value) -> Vec<String> {
        match prop.get("anyOf").and_then(Value::as_array) {
            Some(alternatives) => alternatives.iter().flat_map(types).collect(),
            None => prop["type"]
                .as_str()
                .map(str::to_owned)
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn every_short_form_is_part_of_the_full_definition() {
        for name in SHORT_FORMS {
            let short = short_form(name).unwrap_or_else(|| panic!("{name} has no short form"));
            let full = crate::any_tool::full_definition(name)
                .unwrap_or_else(|| panic!("{name} is not a tool"));
            assert_eq!(short["name"], *name);
            assert_eq!(
                short["inputSchema"].get("required"),
                full["inputSchema"].get("required"),
                "{name}: a short form requires what the tool requires"
            );
            let full_props = full["inputSchema"]["properties"].as_object().unwrap();
            for (key, prop) in short["inputSchema"]["properties"].as_object().unwrap() {
                let original = full_props
                    .get(key)
                    .unwrap_or_else(|| panic!("{name}.{key} is not an argument of the tool"));
                assert_eq!(
                    prop.get("enum"),
                    original.get("enum"),
                    "{name}.{key}: the allowed values are the tool's"
                );
                if let Some(kind) = prop["type"].as_str() {
                    assert!(
                        types(original).iter().any(|t| t == kind),
                        "{name}.{key} is {kind}, the tool takes {:?}",
                        types(original)
                    );
                } else {
                    assert!(original.get("type").is_none(), "{name}.{key} lost its type");
                }
            }
        }
    }

    #[test]
    fn every_short_form_is_shorter_and_points_at_the_rest() {
        for name in SHORT_FORMS {
            let short = short_form(name).unwrap();
            let full = crate::any_tool::full_definition(name).unwrap();
            // At most two thirds of the full definition, or the short form earns nothing.
            assert!(
                size(&short) * 3 <= size(&full) * 2,
                "{name}: {} characters short, {} full",
                size(&short),
                size(&full)
            );
            assert!(
                short["description"].as_str().unwrap().ends_with(MORE),
                "{name} does not say where its other arguments are"
            );
        }
        assert_eq!(short_form("ax_explore"), None);
    }

    #[test]
    fn shorten_replaces_only_the_tools_with_a_short_form() {
        let explore = crate::any_tool::full_definition("ax_explore").unwrap();
        let mut tools = vec![
            explore.clone(),
            crate::any_tool::full_definition("ax_history").unwrap(),
        ];
        shorten(&mut tools);
        assert_eq!(tools[0], explore);
        assert_eq!(Some(tools[1].clone()), short_form("ax_history"));
    }
}

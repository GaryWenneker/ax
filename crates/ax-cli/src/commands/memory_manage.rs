//! `ax memory list|get|edit|enable|disable|forget` and `ax sessions list|get`.
//!
//! Both go through the same handlers as the MCP tools `ax_memory_manage` and
//! `ax_sessions` (in-process, no server), so `--json` prints exactly the
//! `structuredContent` an MCP client gets: same field names, ids and order.

use std::io::Read;

use serde_json::{json, Map, Value};

use super::preflight::invoke_shared_tool;
use crate::commands::resolve_project_root;

/// What `ax memory list` filters on. Each field maps to the MCP argument of the same meaning.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ListArgs {
    pub kind: Option<String>,
    pub text: Option<String>,
    /// Memories stored by this session (MCP: `fromSession`).
    pub from_session: Option<String>,
    pub enabled: Option<bool>,
    /// `kept`, `automatic` or `all` (MCP: `scope`).
    pub scope: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// Fields `ax memory edit` changes; absent fields stay as they are.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct EditArgs {
    pub id: String,
    pub title: Option<String>,
    pub body: Option<String>,
    pub body_stdin: bool,
    pub kind: Option<String>,
    pub tags: Option<String>,
}

pub fn list_params(args: &ListArgs) -> Value {
    let mut p = Map::new();
    p.insert("action".into(), json!("list"));
    if let Some(v) = args.kind.as_deref().filter(|s| !s.is_empty()) {
        p.insert("kind".into(), json!(v));
    }
    if let Some(v) = args.text.as_deref().filter(|s| !s.trim().is_empty()) {
        p.insert("text".into(), json!(v));
    }
    if let Some(v) = args.from_session.as_deref().filter(|s| !s.is_empty()) {
        p.insert("fromSession".into(), json!(v));
    }
    if let Some(v) = args.enabled {
        p.insert("enabled".into(), json!(v));
    }
    if let Some(v) = args.scope.as_deref().filter(|s| !s.is_empty()) {
        p.insert("scope".into(), json!(v));
    }
    if let Some(v) = args.limit {
        p.insert("limit".into(), json!(v));
    }
    if let Some(v) = args.offset {
        p.insert("offset".into(), json!(v));
    }
    Value::Object(p)
}

/// Splits "a, b,,c" into ["a","b","c"].
pub fn tag_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect()
}

pub fn edit_params(args: &EditArgs, stdin_body: Option<String>) -> Result<Value, String> {
    let mut p = Map::new();
    p.insert("action".into(), json!("update"));
    p.insert("id".into(), json!(args.id));
    if let Some(v) = &args.title {
        p.insert("title".into(), json!(v));
    }
    match (args.body.clone(), stdin_body) {
        (Some(_), Some(_)) => return Err("use either --body or --body-stdin, not both".into()),
        (Some(v), None) | (None, Some(v)) => {
            p.insert("body".into(), json!(v));
        }
        (None, None) => {}
    }
    if let Some(v) = &args.kind {
        p.insert("kind".into(), json!(v));
    }
    if let Some(v) = &args.tags {
        p.insert("tags".into(), json!(tag_list(v)));
    }
    if p.len() == 2 {
        return Err(
            "nothing to change: give --title, --body, --body-stdin, --kind or --tags".into(),
        );
    }
    Ok(Value::Object(p))
}

fn print(result: &Value, json_out: bool) -> Result<(), String> {
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(result).map_err(|e| e.to_string())?
        );
    } else {
        println!("{}", ax_mcp::format_tool_result(result));
    }
    Ok(())
}

async fn call(tool: &str, params: Value, json_out: bool) -> Result<(), String> {
    // Same project-root rule as every other command that reads a project (cli-006).
    let root = resolve_project_root(None);
    let result = invoke_shared_tool(&root, tool, params).await?;
    print(&result, json_out)
}

pub async fn run_list(args: ListArgs, json_out: bool) -> Result<(), String> {
    call("ax_memory_manage", list_params(&args), json_out).await
}

pub async fn run_get(id: String, json_out: bool) -> Result<(), String> {
    call(
        "ax_memory_manage",
        json!({"action": "get", "id": id}),
        json_out,
    )
    .await
}

pub async fn run_edit(args: EditArgs, json_out: bool) -> Result<(), String> {
    let stdin_body = if args.body_stdin {
        let mut body = String::new();
        std::io::stdin()
            .read_to_string(&mut body)
            .map_err(|e| format!("cannot read the body from stdin: {e}"))?;
        Some(body)
    } else {
        None
    };
    let params = edit_params(&args, stdin_body)?;
    call("ax_memory_manage", params, json_out).await
}

pub async fn run_set_enabled(id: String, enabled: bool, json_out: bool) -> Result<(), String> {
    call(
        "ax_memory_manage",
        json!({"action": "set_enabled", "id": id, "enabled": enabled}),
        json_out,
    )
    .await
}

/// Forgetting cannot be undone, so the command asks for `--yes`.
pub async fn run_forget(id: String, yes: bool, json_out: bool) -> Result<(), String> {
    if !yes {
        return Err(format!(
            "forgetting removes memory {id} for every agent and cannot be undone; repeat with --yes, or use `ax memory disable {id}` to keep it without agents recalling it"
        ));
    }
    call(
        "ax_memory_manage",
        json!({"action": "forget", "id": id}),
        json_out,
    )
    .await
}

pub async fn run_sessions_list(
    limit: Option<u32>,
    offset: Option<u32>,
    json_out: bool,
) -> Result<(), String> {
    let mut p = Map::new();
    p.insert("action".into(), json!("list"));
    if let Some(v) = limit {
        p.insert("limit".into(), json!(v));
    }
    if let Some(v) = offset {
        p.insert("offset".into(), json!(v));
    }
    call("ax_sessions", Value::Object(p), json_out).await
}

pub async fn run_sessions_get(id: String, json_out: bool) -> Result<(), String> {
    call("ax_sessions", json!({"action": "get", "id": id}), json_out).await
}

/// `ax specs …`: the `ax_specs` tool in-process.
pub async fn run_specs(params: Value, json_out: bool) -> Result<(), String> {
    call("ax_specs", params, json_out).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_params_sends_scope() {
        for scope in ["kept", "automatic", "all"] {
            let args = ListArgs {
                scope: Some(scope.into()),
                ..ListArgs::default()
            };
            assert_eq!(
                list_params(&args),
                json!({"action": "list", "scope": scope})
            );
        }
        let blank = ListArgs {
            scope: Some(String::new()),
            ..ListArgs::default()
        };
        assert_eq!(list_params(&blank), json!({"action": "list"}));
    }

    #[test]
    fn list_arguments_use_the_mcp_names_and_leave_out_empty_filters() {
        assert_eq!(list_params(&ListArgs::default()), json!({"action": "list"}));
        let full = ListArgs {
            kind: Some("decision".into()),
            text: Some("payments".into()),
            from_session: Some("axs_1".into()),
            enabled: Some(false),
            scope: None,
            limit: Some(20),
            offset: Some(40),
        };
        assert_eq!(
            list_params(&full),
            json!({"action": "list", "kind": "decision", "text": "payments", "fromSession": "axs_1", "enabled": false, "limit": 20, "offset": 40})
        );
        let blank = ListArgs {
            kind: Some(String::new()),
            text: Some("  ".into()),
            from_session: Some(String::new()),
            ..ListArgs::default()
        };
        assert_eq!(list_params(&blank), json!({"action": "list"}));
    }

    #[test]
    fn edit_sends_only_what_changes_and_refuses_an_empty_edit() {
        let base = EditArgs {
            id: "m1".into(),
            ..EditArgs::default()
        };
        assert!(edit_params(&base, None)
            .unwrap_err()
            .contains("nothing to change"));
        let edit = EditArgs {
            title: Some("New".into()),
            tags: Some(" a, b ,,c".into()),
            ..base.clone()
        };
        assert_eq!(
            edit_params(&edit, None).unwrap(),
            json!({"action": "update", "id": "m1", "title": "New", "tags": ["a", "b", "c"]})
        );
        assert_eq!(
            edit_params(&base, Some("from stdin".into())).unwrap(),
            json!({"action": "update", "id": "m1", "body": "from stdin"})
        );
        let both = EditArgs {
            body: Some("x".into()),
            ..base
        };
        assert!(edit_params(&both, Some("y".into()))
            .unwrap_err()
            .contains("either"));
    }

    #[tokio::test]
    async fn forget_without_yes_changes_nothing() {
        let err = run_forget("m1".into(), false, false).await.unwrap_err();
        assert!(
            err.contains("--yes") && err.contains("ax memory disable m1"),
            "{err}"
        );
    }
}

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

/// `ax delivery manifest|replay`: the reply of `ax_delivery` as text or JSON.
pub async fn run_delivery(params: Value, json_out: bool) -> Result<(), String> {
    call("ax_delivery", params, json_out).await
}

/// `ax delivery artifact`: the original bytes, written as they are to `out` or
/// standard output. With `--json` the manifest entry and the bytes as base64.
pub async fn run_delivery_artifact(
    mut params: Value,
    out: Option<std::path::PathBuf>,
    json_out: bool,
) -> Result<(), String> {
    use std::io::Write;
    params["encoding"] = json!("base64");
    let root = resolve_project_root(None);
    let mut result = invoke_shared_tool(&root, "ax_delivery", params).await?;
    let content = result["inject"].as_str().unwrap_or_default().to_string();
    if json_out {
        if let Some(object) = result.as_object_mut() {
            object.remove("inject");
        }
        return print(&result, true);
    }
    let bytes = ax_mcp::decode_base64(&content)?;
    match out {
        Some(path) => std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display())),
        None => std::io::stdout()
            .write_all(&bytes)
            .and_then(|()| std::io::stdout().flush())
            .map_err(|e| e.to_string()),
    }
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

/// `ax sessions list` filters; each maps to the `ax_sessions` argument of the same meaning.
#[derive(Debug, Clone, Default)]
pub struct SessionListFilter {
    pub status: Option<String>,
    pub agent: Option<String>,
    pub source: Option<String>,
    pub spec: Option<String>,
    pub plan: Option<String>,
    pub since: Option<String>,
    pub until: Option<String>,
}

/// `YYYY-MM-DD` (start of that day, UTC) or Unix milliseconds, as Unix milliseconds.
fn parse_time_arg(flag: &str, raw: &str) -> Result<i64, String> {
    let raw = raw.trim();
    if let Ok(ms) = raw.parse::<i64>() {
        return Ok(ms);
    }
    let parts: Vec<&str> = raw.split('-').collect();
    if let [y, m, d] = parts.as_slice() {
        if let (Ok(y), Ok(m), Ok(d)) = (y.parse::<i64>(), m.parse::<u32>(), d.parse::<u32>()) {
            if (1..=12).contains(&m) && (1..=31).contains(&d) {
                return Ok(days_from_civil(y, m, d) * 86_400_000);
            }
        }
    }
    Err(format!(
        "--{flag} takes a date (YYYY-MM-DD) or Unix milliseconds, not {raw}"
    ))
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let m = i64::from(m);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn session_list_params(
    limit: Option<u32>,
    offset: Option<u32>,
    filter: SessionListFilter,
) -> Result<Value, String> {
    let mut p = Map::new();
    p.insert("action".into(), json!("list"));
    if let Some(v) = limit {
        p.insert("limit".into(), json!(v));
    }
    if let Some(v) = offset {
        p.insert("offset".into(), json!(v));
    }
    for (key, value) in [
        ("status", filter.status),
        ("agent", filter.agent),
        ("source", filter.source),
        ("spec", filter.spec),
        ("plan", filter.plan),
    ] {
        if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
            p.insert(key.into(), json!(v));
        }
    }
    if let Some(v) = filter.since {
        p.insert("since".into(), json!(parse_time_arg("since", &v)?));
    }
    if let Some(v) = filter.until {
        // End of the given day when a date is given, so `--until 2026-12-02` includes that day.
        let ms = parse_time_arg("until", &v)?;
        let ms = if v.trim().parse::<i64>().is_ok() {
            ms
        } else {
            ms + 86_400_000 - 1
        };
        p.insert("createdBefore".into(), json!(ms));
    }
    Ok(Value::Object(p))
}

pub async fn run_sessions_list(
    limit: Option<u32>,
    offset: Option<u32>,
    filter: SessionListFilter,
    json_out: bool,
) -> Result<(), String> {
    call(
        "ax_sessions",
        session_list_params(limit, offset, filter)?,
        json_out,
    )
    .await
}

pub async fn run_sessions_get(
    id: String,
    limit: Option<u32>,
    offset: Option<u32>,
    json_out: bool,
) -> Result<(), String> {
    let mut params = json!({"action": "get", "id": id});
    if let Some(limit) = limit {
        params["limit"] = json!(limit);
    }
    if let Some(offset) = offset {
        params["offset"] = json!(offset);
    }
    call("ax_sessions", params, json_out).await
}

/// `ax sessions doctor` and `ax sessions repair [--dry-run]`.
pub async fn run_sessions_recovery(
    action: &str,
    dry_run: bool,
    json_out: bool,
) -> Result<(), String> {
    call(
        "ax_sessions",
        json!({"action": action, "dryRun": dry_run}),
        json_out,
    )
    .await
}

/// `ax sessions repair [--dry-run] [--close-stale] [--drop-dangling]`.
pub async fn run_sessions_repair(
    dry_run: bool,
    close_stale: bool,
    drop_dangling: bool,
    json_out: bool,
) -> Result<(), String> {
    call(
        "ax_sessions",
        repair_params(dry_run, close_stale, drop_dangling),
        json_out,
    )
    .await
}

fn repair_params(dry_run: bool, close_stale: bool, drop_dangling: bool) -> Value {
    json!({
        "action": "repair",
        "dryRun": dry_run,
        "closeStale": close_stale,
        "dropDangling": drop_dangling,
    })
}

#[cfg(test)]
mod session_list_tests {
    #[test]
    fn repair_flags_reach_the_tool() {
        assert_eq!(
            super::repair_params(true, true, false),
            serde_json::json!({"action": "repair", "dryRun": true, "closeStale": true, "dropDangling": false})
        );
    }

    use super::*;

    #[test]
    fn dates_and_milliseconds_become_filter_times() {
        assert_eq!(parse_time_arg("since", "0").unwrap(), 0);
        assert_eq!(parse_time_arg("since", "1970-01-02").unwrap(), 86_400_000);
        assert_eq!(
            parse_time_arg("since", "2026-12-02").unwrap(),
            1_796_169_600_000
        );
        assert!(parse_time_arg("since", "yesterday").is_err());
        let p = session_list_params(
            Some(5),
            None,
            SessionListFilter {
                status: Some("completed".into()),
                until: Some("1970-01-01".into()),
                ..SessionListFilter::default()
            },
        )
        .unwrap();
        assert_eq!(p["status"], json!("completed"));
        assert_eq!(p["createdBefore"], json!(86_399_999));
        assert_eq!(p["limit"], json!(5));
    }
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

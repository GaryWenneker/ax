//! `ax_tool`: any ax tool by name, for a tool that `tools/list` does not show.
//!
//! The catalog an agent sees is the default or the lean one (`tool_filter`).
//! Most MCP clients only let a model call a tool that is listed, so a tool the
//! catalog leaves out was callable in name only. `ax_tool` is listed in every
//! catalog and reaches all of them:
//!
//! - without `name` it lists the tools that are not in `tools/list`;
//! - with `schema: true` it returns the named tool's full definition, the text
//!   `ax tool <name> --schema` prints;
//! - otherwise the local server runs the named tool with `arguments`, exactly
//!   as if the client had called that tool ([`unwrap`], the first step of
//!   `tools/call` in `server::dispatch`).
//!
//! A remote server never unwraps. It decides by the tool's name what a caller
//! may run, and a name inside `arguments` would pass those checks unseen: the
//! remote server does not list `ax_tool` and refuses it, and [`unwrap`] itself
//! leaves a remote call alone.

use serde_json::{json, Value};

pub const NAME: &str = "ax_tool";

/// What a remote caller gets. The remote server refuses the name before this.
pub(crate) const REMOTE_REFUSAL: &str =
    "ax_tool is not available on a remote server: call the tool by its own name";

/// Private args key the server sets on a call `ax_tool` answers itself: the
/// caller's `AX_MCP_TOOLS` (null when not set), which decides what its
/// `tools/list` leaves out. A caller cannot send it (`public_args`).
pub(crate) const CATALOG_ARG: &str = "__axTools";

/// Top-level arguments a caller sends with every ax call. Sent next to `name`
/// instead of inside `arguments`, they still reach the tool that runs.
const SHARED_ARGS: [&str; 2] = ["session", "projectPath"];

pub(crate) fn definition() -> Value {
    json!({
        "name": NAME,
        "description": "Any ax tool that is not in this list, by name. Without name: those tools, one line each. schema=true: the named tool's description and every argument. Otherwise it runs the tool with arguments.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "name": { "type": "string" },
                "arguments": { "type": "object" },
                "schema": { "type": "boolean" }
            }
        }
    })
}

/// `ax_explore`, `explore` and `explore-x` all name `ax_explore`/`ax_explore_x`.
pub fn canonical_name(name: &str) -> String {
    let name = name.trim();
    if name.starts_with("ax_") {
        name.to_string()
    } else {
        format!("ax_{}", name.replace('-', "_"))
    }
}

/// The full definition of `name`, whatever the catalog lists: every argument,
/// with the shared ones (`session`, `fresh`, `projectPath`) as `tools/list`
/// shows them.
pub fn full_definition(name: &str) -> Option<Value> {
    let mut found: Vec<Value> = crate::tool_catalog::registry()
        .into_iter()
        .filter(|tool| tool["name"] == name)
        .collect();
    if name != NAME {
        crate::tool_schemas::advertise_fresh(&mut found);
    }
    found.pop()
}

/// The tool name inside an `ax_tool` call, when it names one.
fn target(args: &Value) -> Option<String> {
    args.get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(canonical_name)
}

fn wants_schema(args: &Value) -> bool {
    args.get("schema").and_then(Value::as_bool).unwrap_or(false)
}

/// Why a call that names a tool cannot run it, if it cannot.
fn refusal(target: &str, args: &Value) -> Option<String> {
    if target == NAME {
        return Some("ax_tool does not run itself: name another tool".into());
    }
    if full_definition(target).is_none() {
        return Some(format!(
            "No ax tool named {target}. ax_tool without a name lists the tools that are not in tools/list."
        ));
    }
    match args.get("arguments") {
        None | Some(Value::Null | Value::Object(_)) => None,
        Some(_) => Some("ax_tool: arguments must be an object".into()),
    }
}

/// The first step of a local `tools/call`: an `ax_tool` call that runs a tool
/// becomes a call of that tool, so every later step (private keys, argument
/// checks, chat, caches, call log) sees the tool's own name and arguments.
///
/// Returns the call unchanged when it is not `ax_tool`, when it asks for the
/// list or a schema, or when it cannot run (`answer` then says why). `Err` for
/// a remote engine.
pub(crate) fn unwrap(remote: bool, name: String, args: Value) -> Result<(String, Value), String> {
    if name != NAME {
        return Ok((name, args));
    }
    if remote {
        return Err(REMOTE_REFUSAL.into());
    }
    let Some(target) = target(&args) else {
        return Ok((name, args));
    };
    if wants_schema(&args) || refusal(&target, &args).is_some() {
        return Ok((name, args));
    }
    let mut inner = match args.get("arguments") {
        Some(Value::Object(map)) => map.clone(),
        _ => serde_json::Map::new(),
    };
    for key in SHARED_ARGS {
        if let (false, Some(value)) = (inner.contains_key(key), args.get(key)) {
            inner.insert(key.to_string(), value.clone());
        }
    }
    Ok((target, Value::Object(inner)))
}

/// The value of `AX_MCP_TOOLS`, parsed: which catalog `tools/list` shows.
type Catalog = Option<std::collections::HashSet<String>>;

/// What `ax_tool` answers itself: the list, a schema, or why a call did not run.
pub(crate) fn answer(has_policy: bool, args: &Value) -> Result<Value, String> {
    let catalog = match args.get(CATALOG_ARG) {
        Some(tools) => crate::tool_filter::resolve_tool_allowlist_from(tools.as_str()),
        // Called outside a server request: this process's own setting.
        None => crate::tool_filter::resolve_tool_allowlist(),
    };
    answer_for(has_policy, &catalog, args)
}

fn answer_for(has_policy: bool, catalog: &Catalog, args: &Value) -> Result<Value, String> {
    let Some(target) = target(args) else {
        let short_forms: &[&str] = if crate::tool_filter::is_lean(catalog) {
            crate::lean_catalog::SHORT_FORMS
        } else {
            &[]
        };
        return Ok(json!({
            "text": list_text(&unlisted_for(has_policy, catalog), short_forms)
        }));
    };
    if wants_schema(args) {
        let tool = full_definition(&target).ok_or_else(|| {
            format!("No ax tool named {target}. ax_tool without a name lists the tools that are not in tools/list.")
        })?;
        let listed = listed_names(has_policy, catalog).contains(&target);
        return Ok(json!({ "text": render_schema(&tool, CallForm::Mcp { listed }) }));
    }
    if let Some(why) = refusal(&target, args) {
        return Err(why);
    }
    // A run is unwrapped by the local MCP server before it gets here.
    Err(format!(
        "ax_tool runs a tool only through the local MCP server or `ax tool`: call {target} by its own name"
    ))
}

fn listed_names(has_policy: bool, catalog: &Catalog) -> Vec<String> {
    crate::tools::ToolHandler::list_tools_for(has_policy, catalog.clone())["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect()
}

fn unlisted_for(has_policy: bool, catalog: &Catalog) -> Vec<(String, String)> {
    not_listed(&listed_names(has_policy, catalog))
}

/// Every tool whose name is not in `listed`, with one line on what it is for,
/// sorted by name.
pub fn not_listed(listed: &[String]) -> Vec<(String, String)> {
    let mut tools: Vec<(String, String)> = crate::tool_catalog::registry()
        .iter()
        .filter_map(|tool| {
            let name = tool["name"].as_str()?;
            (!listed.iter().any(|l| l == name)).then(|| (name.to_string(), summary(tool)))
        })
        .collect();
    tools.sort();
    tools
}

/// One line on a tool: what it answers when the catalog says so, otherwise the
/// first sentence of its description.
fn summary(tool: &Value) -> String {
    let name = tool["name"].as_str().unwrap_or("");
    if let Some(entry) = crate::tool_catalog::entry(name).filter(|e| !e.answers.is_empty()) {
        return one_line(entry.answers);
    }
    let description = tool["description"].as_str().unwrap_or("");
    one_line(description.lines().next().unwrap_or(""))
}

/// The longest line the list gives one tool.
const SUMMARY_CHARS: usize = 100;

/// The first sentence of `text` in at most [`SUMMARY_CHARS`] characters. A
/// longer sentence ends at its last clause (`; `) or word that fits: never a
/// half word, an opened bracket or punctuation left hanging.
fn one_line(text: &str) -> String {
    // ". " ends a sentence before a capital: "e.g. the editor" goes on.
    let end = text
        .match_indices(". ")
        .find(|(at, _)| {
            text[at + 2..]
                .chars()
                .next()
                .is_some_and(char::is_uppercase)
        })
        .map_or(text.len(), |(at, _)| at);
    let sentence = text[..end].trim().trim_end_matches('.');
    let mut line: String = sentence.chars().take(SUMMARY_CHARS).collect();
    if line.len() < sentence.len() {
        let cut = line
            .rfind("; ")
            .or_else(|| line.rfind(' '))
            .unwrap_or(line.len());
        line.truncate(cut);
    }
    if let Some(open) = line.rfind('(').filter(|open| !line[*open..].contains(')')) {
        line.truncate(open);
    }
    line.trim_end_matches(|c: char| c.is_whitespace() || ",;:-/".contains(c))
        .to_string()
}

fn list_text(tools: &[(String, String)], short_forms: &[&str]) -> String {
    let mut out = format!(
        "{} ax tools are not in tools/list.\nRun one: ax_tool {{\"name\": \"<name>\", \"arguments\": {{...}}}}\nIts arguments: ax_tool {{\"name\": \"<name>\", \"schema\": true}}\n\n",
        tools.len()
    );
    for (name, summary) in tools {
        out.push_str(&format!("  {name:<28} {summary}\n"));
    }
    if !short_forms.is_empty() {
        out.push_str(&format!(
            "\nListed in a short form (schema=true shows every argument): {}.\n",
            short_forms.join(", ")
        ));
    }
    out
}

/// How the last line of a schema says to call the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallForm {
    /// `ax tool <name> --args '<json>'`.
    Cli,
    /// Through `ax_tool`, and by its own name when `tools/list` shows it.
    Mcp { listed: bool },
}

/// A JSON Schema type as one short word: `string`, `array of string`,
/// `integer|string` for an `anyOf`.
fn schema_type(prop: &Value) -> String {
    if let Some(alts) = prop
        .get("anyOf")
        .or_else(|| prop.get("oneOf"))
        .and_then(Value::as_array)
    {
        let names: Vec<String> = alts.iter().map(schema_type).collect();
        return names.join("|");
    }
    let base = match prop.get("type") {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Array(ts)) => ts
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("|"),
        _ => "any".into(),
    };
    if base == "array" {
        if let Some(items) = prop.get("items") {
            return format!("array of {}", schema_type(items));
        }
    }
    base
}

/// Readable help for one MCP tool: description, then one line per argument
/// with its type, `required`, allowed values, default and description. The
/// same text for `ax tool <name> --schema` and `ax_tool` with `schema: true`.
pub fn render_schema(tool: &Value, call: CallForm) -> String {
    let name = tool.get("name").and_then(Value::as_str).unwrap_or("?");
    let description = tool
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let mut out = format!("{name}\n");
    if !description.is_empty() {
        out.push_str(&format!("\n{description}\n"));
    }
    let input = tool.get("inputSchema").cloned().unwrap_or(Value::Null);
    let required: Vec<&str> = input
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let props = input.get("properties").and_then(Value::as_object);
    match props {
        Some(props) if !props.is_empty() => {
            out.push_str("\nArguments:\n");
            for (key, prop) in props {
                let mut head = format!("  {key} ({}", schema_type(prop));
                if required.contains(&key.as_str()) {
                    head.push_str(", required");
                }
                head.push(')');
                out.push_str(&head);
                out.push('\n');
                if let Some(values) = prop.get("enum").and_then(Value::as_array) {
                    let values: Vec<String> = values
                        .iter()
                        .map(|v| v.as_str().map(str::to_owned).unwrap_or(v.to_string()))
                        .collect();
                    out.push_str(&format!("      one of: {}\n", values.join(", ")));
                }
                if let Some(default) = prop.get("default") {
                    out.push_str(&format!("      default: {default}\n"));
                }
                if let Some(text) = prop.get("description").and_then(Value::as_str) {
                    for line in text.trim().lines() {
                        out.push_str(&format!("      {line}\n"));
                    }
                }
            }
        }
        _ => out.push_str("\nArguments: none\n"),
    }
    let example = required
        .first()
        .map(|k| format!("{{\"{k}\": ...}}"))
        .unwrap_or_else(|| "{}".into());
    let through = format!("ax_tool {{\"name\": \"{name}\", \"arguments\": {example}}}");
    out.push_str(&match call {
        CallForm::Cli => format!("\nCall: ax tool {name} --args '{example}'\n"),
        CallForm::Mcp { listed: true } => format!("\nCall: {name} {example}, or {through}\n"),
        CallForm::Mcp { listed: false } => format!("\nCall: {through}\n"),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(args: Value) -> Result<(String, Value), String> {
        unwrap(false, NAME.to_string(), args)
    }

    #[test]
    fn a_call_of_another_tool_is_left_alone() {
        let args = json!({"name": "ax_cost", "arguments": {"a": 1}});
        assert_eq!(
            unwrap(false, "ax_search".into(), args.clone()),
            Ok(("ax_search".into(), args.clone()))
        );
        // Also on a remote engine: only `ax_tool` itself is refused there.
        assert_eq!(
            unwrap(true, "ax_search".into(), args.clone()),
            Ok(("ax_search".into(), args))
        );
    }

    #[test]
    fn a_run_becomes_a_call_of_the_named_tool() {
        assert_eq!(
            call(json!({"name": "ax_cost", "arguments": {"action": "limits"}})),
            Ok(("ax_cost".into(), json!({"action": "limits"})))
        );
        // Short names resolve as `ax tool` resolves them; no arguments is an empty object.
        assert_eq!(
            call(json!({"name": "neural-status"})),
            Ok(("ax_neural_status".into(), json!({})))
        );
        assert_eq!(
            call(json!({"name": " cost ", "arguments": null})),
            Ok(("ax_cost".into(), json!({})))
        );
    }

    #[test]
    fn the_chat_and_project_sent_next_to_the_name_reach_the_tool() {
        let (name, args) = call(json!({
            "name": "ax_history",
            "arguments": {"query": "catalog"},
            "session": "chat-1",
            "projectPath": "/p",
            "schema": false
        }))
        .unwrap();
        assert_eq!(name, "ax_history");
        assert_eq!(
            args,
            json!({"query": "catalog", "session": "chat-1", "projectPath": "/p"})
        );
        // The tool's own arguments win.
        let (_, args) = call(json!({
            "name": "ax_history",
            "arguments": {"session": "inner"},
            "session": "outer"
        }))
        .unwrap();
        assert_eq!(args, json!({"session": "inner"}));
    }

    #[test]
    fn the_list_a_schema_and_a_call_that_cannot_run_stay_with_ax_tool() {
        for args in [
            json!({}),
            Value::Null,
            json!({"name": "  "}),
            json!({"name": "ax_cost", "schema": true}),
            // Cannot run: itself, an unknown tool, arguments that are no object.
            json!({"name": "ax_tool", "arguments": {"name": "ax_index"}}),
            json!({"name": "tool", "arguments": {"name": "ax_index"}}),
            json!({"name": "ax_no_such_tool"}),
            json!({"name": "ax_cost", "arguments": "limits"}),
            json!({"name": "ax_cost", "arguments": ["limits"]}),
        ] {
            assert_eq!(call(args.clone()), Ok((NAME.to_string(), args)));
        }
    }

    #[test]
    fn a_remote_engine_never_unwraps() {
        for args in [
            json!({}),
            json!({"name": "ax_cost", "schema": true}),
            json!({"name": "ax_index", "arguments": {"force": true}}),
        ] {
            assert_eq!(
                unwrap(true, NAME.to_string(), args),
                Err(REMOTE_REFUSAL.to_string())
            );
        }
    }

    fn catalog(raw: Option<&str>) -> Catalog {
        crate::tool_filter::resolve_tool_allowlist_from(raw)
    }

    fn text(reply: Value) -> String {
        reply["text"].as_str().unwrap().to_string()
    }

    #[test]
    fn without_a_name_it_lists_the_tools_the_catalog_leaves_out() {
        let default = text(answer_for(true, &catalog(None), &json!({})).unwrap());
        for name in crate::tool_filter::ON_REQUEST_TOOLS
            .iter()
            .chain(crate::tool_filter::GATED_BY_DESIGN)
        {
            assert!(
                default.contains(&format!("  {name} ")),
                "{name} is not in the list"
            );
        }
        // A fact source has the line the answer catalogue gives it.
        assert!(
            default.contains(
                "  ax_cost                      estimated model cost and Claude's plan limits\n"
            ),
            "{default}"
        );
        for listed in ["ax_explore", "ax_preflight", "ax_history", NAME] {
            assert!(
                !default.contains(&format!("  {listed} ")),
                "{listed} is listed already"
            );
        }
        assert!(!default.contains("short form"), "{default}");

        // Named in AX_MCP_TOOLS, a tool is listed and leaves this list.
        let named = text(answer_for(true, &catalog(Some("cost")), &json!({})).unwrap());
        assert!(!named.contains("  ax_cost "), "{named}");
        // The lean catalog adds which tools it lists in a short form.
        let lean = text(answer_for(true, &catalog(Some("lean")), &json!({})).unwrap());
        assert!(
            lean.ends_with("ax_remember, ax_recall, ax_history, ax_artifact.\n"),
            "{lean}"
        );
        // Every tool is listed: nothing is left.
        let all = text(answer_for(true, &catalog(Some("all")), &json!({})).unwrap());
        assert!(
            all.starts_with("0 ax tools are not in tools/list."),
            "{all}"
        );
        // Without policy the policy tools are not listed, so they are here.
        let no_policy = text(answer_for(false, &catalog(None), &json!({})).unwrap());
        assert!(no_policy.contains("  ax_guard "), "{no_policy}");
    }

    #[test]
    fn schema_true_returns_every_argument_also_of_a_tool_in_a_short_form() {
        let ask = json!({"name": "history", "schema": true});
        let lean = text(answer_for(true, &catalog(Some("lean")), &ask).unwrap());
        for argument in [
            "  vendor (string)",
            "  conversations (boolean)",
            "  depth (string)",
        ] {
            assert!(lean.contains(argument), "{argument} is missing:\n{lean}");
        }
        assert!(
            lean.ends_with(
                "Call: ax_history {}, or ax_tool {\"name\": \"ax_history\", \"arguments\": {}}\n"
            ),
            "{lean}"
        );
        // The catalog changes how a tool is listed, never its definition.
        assert_eq!(lean, text(answer_for(true, &catalog(None), &ask).unwrap()));

        let cost = json!({"name": "ax_cost", "schema": true});
        let unlisted = text(answer_for(true, &catalog(None), &cost).unwrap());
        assert!(
            unlisted.ends_with("Call: ax_tool {\"name\": \"ax_cost\", \"arguments\": {}}\n"),
            "{unlisted}"
        );
        assert_eq!(
            unlisted,
            render_schema(
                &full_definition("ax_cost").unwrap(),
                CallForm::Mcp { listed: false }
            )
        );
    }

    #[test]
    fn a_call_that_cannot_run_says_why() {
        for (args, expected) in [
            (
                json!({"name": "ax_tool", "arguments": {"name": "ax_index"}}),
                "does not run itself",
            ),
            (
                json!({"name": "ax_no_such_tool"}),
                "No ax tool named ax_no_such_tool",
            ),
            (
                json!({"name": "ax_cost", "arguments": "limits"}),
                "arguments must be an object",
            ),
            (
                json!({"name": "ax_no_such_tool", "schema": true}),
                "No ax tool named",
            ),
            // A run that reached the handler was not unwrapped by the server.
            (
                json!({"name": "ax_cost", "arguments": {}}),
                "call ax_cost by its own name",
            ),
        ] {
            let error = answer_for(true, &catalog(None), &args).unwrap_err();
            assert!(error.contains(expected), "{args}: {error}");
        }
    }

    #[test]
    fn the_definition_takes_a_name_arguments_and_schema() {
        let tool = definition();
        let props = tool["inputSchema"]["properties"].as_object().unwrap();
        assert_eq!(
            props.keys().map(String::as_str).collect::<Vec<_>>(),
            ["arguments", "name", "schema"]
        );
        assert!(tool["inputSchema"].get("required").is_none());
        // The registry holds it, so `ax tool ax_tool --schema` and the catalog know it.
        assert_eq!(full_definition(NAME), Some(tool));
    }

    #[test]
    fn a_full_definition_has_every_argument_tools_list_shows() {
        let history = full_definition("ax_history").unwrap();
        let props = history["inputSchema"]["properties"].as_object().unwrap();
        for key in [
            "query",
            "since",
            "depth",
            "vendor",
            "conversations",
            "projectPath",
        ] {
            assert!(props.contains_key(key), "ax_history lacks {key}");
        }
        let explore = full_definition("ax_explore").unwrap();
        for key in ["fresh", "session", "projectPath"] {
            assert!(
                explore["inputSchema"]["properties"].get(key).is_some(),
                "ax_explore lacks {key}"
            );
        }
        assert_eq!(full_definition("ax_no_such_tool"), None);
    }

    #[test]
    fn schema_lists_every_argument_with_type_required_and_enum() {
        let tool = json!({
            "name": "ax_durable",
            "description": "Store durable state.",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": {"type": "string", "enum": ["put", "get"], "description": "What to do"},
                    "files": {"anyOf": [{"type": "array", "items": {"type": "string"}}, {"type": "string"}]},
                    "limit": {"type": "integer", "default": 10}
                }
            }
        });
        let text = render_schema(&tool, CallForm::Cli);
        assert!(
            text.starts_with("ax_durable\n\nStore durable state.\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "  action (string, required)\n      one of: put, get\n      What to do\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("  files (array of string|string)\n"),
            "{text}"
        );
        assert!(
            text.contains("  limit (integer)\n      default: 10\n"),
            "{text}"
        );
        assert!(
            text.ends_with("Call: ax tool ax_durable --args '{\"action\": ...}'\n"),
            "{text}"
        );
        // Over MCP the same text ends with the MCP call.
        let unlisted = render_schema(&tool, CallForm::Mcp { listed: false });
        assert_eq!(
            unlisted.strip_suffix(
                "Call: ax_tool {\"name\": \"ax_durable\", \"arguments\": {\"action\": ...}}\n"
            ),
            text.strip_suffix("Call: ax tool ax_durable --args '{\"action\": ...}'\n")
        );
        let listed = render_schema(&tool, CallForm::Mcp { listed: true });
        assert!(
            listed.ends_with(
                "Call: ax_durable {\"action\": ...}, or ax_tool {\"name\": \"ax_durable\", \"arguments\": {\"action\": ...}}\n"
            ),
            "{listed}"
        );
    }

    #[test]
    fn schema_without_arguments_says_so() {
        let tool = json!({"name": "ax_status", "inputSchema": {"type": "object"}});
        let text = render_schema(&tool, CallForm::Cli);
        assert!(text.contains("Arguments: none"), "{text}");
        assert!(text.contains("--args '{}'"), "{text}");
    }

    #[test]
    fn a_tool_left_out_of_the_default_list_still_has_its_schema() {
        let tool = full_definition("ax_track").expect("ax_track is in the registry");
        assert!(render_schema(&tool, CallForm::Cli).contains("ax_track"));
    }

    #[test]
    fn a_summary_is_a_whole_sentence_clause_or_word() {
        // Short text stays as it is, without its last period.
        assert_eq!(one_line("Find callers."), "Find callers");
        assert_eq!(one_line("Index stats. More below."), "Index stats");
        // "e.g. " is no sentence end, and a bracket the cut leaves open goes.
        assert_eq!(
            one_line("Feed in diagnostics gathered by the agent (e.g. from the editor or a linter run that took a long while to finish). Then more."),
            "Feed in diagnostics gathered by the agent"
        );
        // A sentence that does not fit ends at its last clause that does.
        let clauses = format!(
            "A short answer over what ax found (history, memories); CLI: ax answer {}",
            "x".repeat(60)
        );
        assert_eq!(
            one_line(&clauses),
            "A short answer over what ax found (history, memories)"
        );
        // Without a clause, at the last word that fits, and no comma is left hanging.
        let words = format!(
            "{} threads, state and the history of every single action",
            "status, ".repeat(11)
        );
        let line = one_line(&words);
        assert!(line.chars().count() <= SUMMARY_CHARS, "{line}");
        assert!(words.starts_with(&line), "{line}");
        assert!(
            line.ends_with("status") || line.ends_with("threads"),
            "{line}"
        );
        // Every tool ax has: within the limit, nothing hanging.
        for tool in crate::tool_catalog::registry() {
            let line = summary(&tool);
            let name = tool["name"].as_str().unwrap_or_default();
            assert!(!line.is_empty(), "{name} has no summary");
            assert!(line.chars().count() <= SUMMARY_CHARS, "{name}: {line}");
            assert!(
                !line.ends_with(|c: char| c.is_whitespace() || ",;:-/(".contains(c)),
                "{name}: {line}"
            );
            assert_eq!(
                line.matches('(').count(),
                line.matches(')').count(),
                "{name}: {line}"
            );
        }
    }

    #[test]
    fn the_list_names_each_tool_once_with_one_line() {
        let text = list_text(
            &[
                ("ax_cost".into(), "estimated model cost".into()),
                ("ax_index".into(), "Rebuild the index".into()),
            ],
            &[],
        );
        assert!(
            text.starts_with("2 ax tools are not in tools/list."),
            "{text}"
        );
        assert!(
            text.contains("  ax_cost                      estimated model cost\n"),
            "{text}"
        );
        assert!(!text.contains("short form"), "{text}");
        let lean = list_text(&[], &["ax_history", "ax_recall"]);
        assert!(
            lean.ends_with("Listed in a short form (schema=true shows every argument): ax_history, ax_recall.\n"),
            "{lean}"
        );
    }
}

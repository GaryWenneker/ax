//! What each MCP tool is to an answer: a fact source (read-only, returns facts
//! an answer may rest on), an action (writes or changes; never called by the
//! answer path) or internal (part of an agent's own loop or of the answer path).
//!
//! The answer catalogue is generated from the tool registry (`tools/list`, the
//! list `ax tool --list` shows) joined with this classification: every fact
//! source with what it answers, the intents it serves, the actions it may be
//! called with, its argument schema from the registry and its CLI equivalent.
//! AX Admin's question router reads that catalogue (generated JSON), and the
//! docs page "Answer tools" is written from it. Tests fail when a registered
//! tool has no classification, so a new tool is never silently missed.

use serde_json::{json, Value};

/// The kinds of question ax answers; the same list as AX Admin's `askAx.ts`.
pub const INTENTS: &[&str] = &[
    "activity", "files", "time", "commit", "session", "memory", "notes", "code", "rules", "calls",
    "status", "specs",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Fact,
    Action,
    Internal,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Fact => "fact",
            Kind::Action => "action",
            Kind::Internal => "internal",
        }
    }
}

/// One tool's classification.
pub struct Entry {
    pub name: &'static str,
    pub kind: Kind,
    /// "Answers questions about …" (fact sources).
    pub answers: &'static str,
    /// The intents it serves (fact sources).
    pub intents: &'static [&'static str],
    /// The `action` values that only read; empty when the tool has no action
    /// or every call reads. The answer path may use no other action.
    pub read_actions: &'static [&'static str],
    /// The dedicated CLI command, when there is one (`ax tool <name>` always works).
    pub cli: Option<&'static str>,
}

const fn fact(
    name: &'static str,
    answers: &'static str,
    intents: &'static [&'static str],
    read_actions: &'static [&'static str],
    cli: Option<&'static str>,
) -> Entry {
    Entry {
        name,
        kind: Kind::Fact,
        answers,
        intents,
        read_actions,
        cli,
    }
}

const fn action(name: &'static str) -> Entry {
    Entry {
        name,
        kind: Kind::Action,
        answers: "",
        intents: &[],
        read_actions: &[],
        cli: None,
    }
}

const fn internal(name: &'static str) -> Entry {
    Entry {
        name,
        kind: Kind::Internal,
        answers: "",
        intents: &[],
        read_actions: &[],
        cli: None,
    }
}

/// Fact sources whose reads take no `action`: their `action` values change
/// something, so the answer path may not pass `action` at all.
pub const ACTION_ONLY_WRITES: &[&str] = &["ax_history"];

pub const CATALOG: &[Entry] = &[
    // Code
    fact(
        "ax_explore",
        "how code works: the symbols a question is about, their source and call spine",
        &["code"],
        &[],
        Some("ax explore"),
    ),
    fact(
        "ax_node",
        "one symbol: its full source, callers and callees",
        &["code"],
        &[],
        Some("ax node"),
    ),
    fact(
        "ax_search",
        "where a symbol is defined, by name (and by meaning with a model)",
        &["code"],
        &[],
        Some("ax query"),
    ),
    fact(
        "ax_callers",
        "who calls a symbol",
        &["code"],
        &[],
        Some("ax callers"),
    ),
    fact(
        "ax_callees",
        "what a symbol calls",
        &["code"],
        &[],
        Some("ax callees"),
    ),
    fact(
        "ax_impact",
        "what a change to a symbol affects",
        &["code"],
        &[],
        Some("ax impact"),
    ),
    fact(
        "ax_cycles",
        "call-graph cycles",
        &["code"],
        &[],
        Some("ax cycles"),
    ),
    fact(
        "ax_path",
        "how one symbol reaches another",
        &["code"],
        &[],
        Some("ax path"),
    ),
    fact(
        "ax_api",
        "the public API of a module or folder",
        &["code"],
        &[],
        Some("ax api"),
    ),
    fact(
        "ax_insights",
        "the architecture: subsystems, most-connected concepts, surprising links",
        &["code"],
        &[],
        Some("ax insights"),
    ),
    fact(
        "ax_report",
        "a full architecture report",
        &["code"],
        &[],
        Some("ax report"),
    ),
    fact(
        "ax_affected",
        "which tests a change affects",
        &["code"],
        &[],
        Some("ax affected"),
    ),
    fact(
        "ax_graph",
        "the code graph around a symbol or domain",
        &["code"],
        &["slice", "as_of", "recent", "domain", "node"],
        None,
    ),
    fact(
        "ax_files",
        "the project's files and what the index leaves out",
        &["code", "files"],
        &["list", "table", "exclusions"],
        Some("ax files"),
    ),
    fact(
        "ax_context",
        "the context ax would build for a task",
        &["code"],
        &[],
        Some("ax context"),
    ),
    fact(
        "ax_neural_search",
        "memories and code found by meaning",
        &["code", "memory"],
        &[],
        None,
    ),
    // History, memory, notes, sessions
    fact(
        "ax_history",
        "what was done when: turns, chats and commits by period, topic, agent, folder or commit",
        &["activity", "files", "time", "commit"],
        // Every call without `action` reads; `action` is the claude.ai import,
        // which the answer path never uses (see ACTION_ONLY_WRITES).
        &[],
        Some("ax history"),
    ),
    fact(
        "ax_recall",
        "decisions, fixes, lessons and memories",
        &["memory"],
        &[],
        Some("ax recall"),
    ),
    fact(
        "ax_memory_manage",
        "the memories in the vault, one by one",
        &["memory"],
        &["list", "get"],
        Some("ax memory"),
    ),
    fact(
        "ax_project_memory",
        "the project memory notes and what a preflight shows of them",
        &["notes"],
        &["list", "get", "preflight"],
        Some("ax notes"),
    ),
    fact(
        "ax_intel",
        "project intelligence: earlier work on a topic, kept turns, topic notes and proposed memories",
        &["notes", "activity"],
        &["overview", "topic", "turns", "earlier_work", "proposals"],
        Some("ax intel"),
    ),
    fact(
        "ax_track",
        "cached pull request and work item state and its history: status, draft, reviewers and votes, threads, state, own actions",
        &["activity"],
        &["get", "history", "list"],
        Some("ax track"),
    ),
    fact(
        "ax_artifact",
        "versioned documents of the project: plans, reports, overviews and their versions",
        &["notes", "specs"],
        &["list", "search", "get", "diff"],
        Some("ax artifact"),
    ),
    fact(
        "ax_sessions",
        "the agents' sessions: status, agent, folder, turns",
        &["session"],
        &["list", "get", "context"],
        Some("ax sessions"),
    ),
    fact(
        "ax_delivery",
        "what a finished turn delivered",
        &["session", "specs"],
        &["manifest", "artifact"],
        Some("ax delivery"),
    ),
    // Rules and skills
    fact(
        "ax_rules",
        "the rules that apply to a prompt or files",
        &["rules"],
        &[],
        Some("ax rules"),
    ),
    fact(
        "ax_skill",
        "the skills of the project, or one skill",
        &["rules"],
        &[],
        Some("ax skill"),
    ),
    fact(
        "ax_agents",
        "the agent definitions of the project",
        &["rules"],
        &[],
        Some("ax agent"),
    ),
    fact(
        "ax_policy_manage",
        "one rule, skill or agent in full, or what waits for approval",
        &["rules"],
        &["get", "pending"],
        None,
    ),
    fact(
        "ax_policy_index",
        "the policy audit and its history",
        &["rules"],
        &["audit", "history"],
        None,
    ),
    fact(
        "ax_seeding",
        "which bundled skills and rules the project uses",
        &["rules"],
        &["list", "plan"],
        None,
    ),
    fact(
        "ax_neural_predict",
        "which skills, rules and files a task is predicted to need",
        &["rules"],
        &[],
        None,
    ),
    // Calls, usage, cost
    fact(
        "ax_logs",
        "the MCP call log: tools called, outcomes, durations, sizes",
        &["calls"],
        &[],
        None,
    ),
    fact(
        "ax_tool_economics",
        "model use, tokens and estimated cost this month",
        &["calls"],
        &[],
        Some("ax costs"),
    ),
    fact(
        "ax_optimization_advice",
        "where a cheaper call would have done",
        &["calls"],
        &[],
        Some("ax savings"),
    ),
    fact(
        "ax_cost",
        "estimated model cost and Claude's plan limits",
        &["calls"],
        &["usage", "limits"],
        Some("ax costs"),
    ),
    fact(
        "ax_budget",
        "the budget decision and month-to-date spend",
        &["calls"],
        &["check"],
        Some("ax budget"),
    ),
    // Status
    fact(
        "ax_status",
        "the index: size, freshness, pending changes",
        &["status"],
        &[],
        Some("ax status"),
    ),
    fact(
        "ax_cache_status",
        "the context and file-token caches",
        &["status"],
        &[],
        Some("ax cache"),
    ),
    fact(
        "ax_lsp",
        "the language servers ax found",
        &["status"],
        &["status"],
        Some("ax lsp"),
    ),
    fact(
        "ax_settings",
        "the project settings",
        &["status"],
        &["get"],
        Some("ax settings"),
    ),
    fact(
        "ax_offline",
        "the offline event spool",
        &["status"],
        &[
            "status",
            "list",
            "inspect",
            "validate",
            "conflicts",
            "doctor",
            "clients",
        ],
        Some("ax offline"),
    ),
    fact(
        "ax_bridge",
        "messages, tasks and findings between agents on the bridge",
        &["activity"],
        &["inbox", "thread", "tasks", "findings"],
        Some("ax bridge"),
    ),
    fact(
        "ax_neural_status",
        "the neural layer and its measured effect",
        &["status"],
        &[],
        Some("ax neural status"),
    ),
    fact(
        "ax_neural_model_list",
        "the registered neural models",
        &["status"],
        &[],
        Some("ax neural models"),
    ),
    fact(
        "ax_neural_model_status",
        "the promoted checksum of a model",
        &["status"],
        &[],
        Some("ax neural model-status"),
    ),
    fact(
        "ax_neural_explain",
        "the ranking weights and model status",
        &["status"],
        &[],
        Some("ax neural explain"),
    ),
    fact(
        "ax_neural_model",
        "the local models: installed, active, progress",
        &["status"],
        &["list", "check", "progress", "status"],
        Some("ax model"),
    ),
    // Specs and plans
    fact(
        "ax_specs",
        "the specs and plans and their revisions",
        &["specs"],
        &["list", "get", "plan"],
        Some("ax specs"),
    ),
    fact(
        "ax_spec_tree",
        "the specs and their plans as a tree",
        &["specs"],
        &[],
        Some("ax spec-tree"),
    ),
    fact(
        "ax_spec_compare",
        "how two plan revisions differ",
        &["specs"],
        &[],
        Some("ax spec-compare"),
    ),
    fact(
        "ax_spec_provenance",
        "the session, turn and revision a plan was written against",
        &["specs"],
        &[],
        Some("ax spec-provenance"),
    ),
    fact(
        "ax_spec_review",
        "finished plans waiting for a parent spec",
        &["specs"],
        &[],
        Some("ax spec-review"),
    ),
    // Actions: they write or change, and an answer never calls them.
    action("ax_policy_capture"),
    action("ax_index"),
    action("ax_sync"),
    action("ax_ship"),
    action("ax_remember"),
    action("ax_neural_feedback"),
    action("ax_neural_graph"),
    action("ax_neural_register"),
    action("ax_neural_learn"),
    action("ax_neural_evaluate"),
    action("ax_neural_promote"),
    action("ax_neural_rollback"),
    action("ax_spec_create"),
    action("ax_spec_plan"),
    action("ax_spec_revise"),
    action("ax_spec_amend"),
    action("ax_spec_link"),
    action("ax_spec_select"),
    action("ax_spec_approve"),
    action("ax_spec_flag"),
    action("ax_spec_policy"),
    action("ax_spec_compatibility"),
    action("ax_orchestration"),
    action("ax_replication"),
    // Internal: an agent's own loop, the answer path itself, or heavy test runs.
    internal("ax_preflight"),
    internal("ax_guard"),
    internal("ax_session"),
    internal("ax_durable"),
    internal("ax_expand"),
    internal("ax_stash"),
    internal("ax_tool"),
    internal("ax_diagnostics"),
    internal("ax_answer"),
    internal("ax_neural_rank"),
    internal("ax_neural_share"),
    internal("ax_neural_benchmark"),
    internal("ax_neural_benchmark_abc"),
    internal("ax_neural_embed_bakeoff"),
    internal("ax_neural_agent_eval"),
];

pub fn entry(name: &str) -> Option<&'static Entry> {
    CATALOG.iter().find(|e| e.name == name)
}

/// Every tool definition ax can offer, whatever `AX_MCP_TOOLS` filters from `tools/list`.
pub fn registry() -> Vec<Value> {
    use crate::tool_schemas as s;
    let mut tools = vec![
        s::explore_tool(),
        s::preflight_tool(),
        s::capture_tool(),
        s::rules_tool(),
        s::skill_tool(),
        s::guard_tool(),
    ];
    tools.extend(s::extra_tools());
    tools.push(crate::any_tool::definition());
    tools
}

/// The answer catalogue: every registered fact source with its schema from the
/// registry, and every other tool with its kind. Sorted by name.
pub fn answer_catalog() -> Value {
    let mut tools: Vec<Value> = registry()
        .into_iter()
        .filter_map(|tool| {
            let name = tool.get("name")?.as_str()?.to_string();
            let e = entry(&name)?;
            let description = tool
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("");
            let first = description
                .split(". ")
                .next()
                .unwrap_or("")
                .trim_end_matches('.');
            Some(if e.kind == Kind::Fact {
                json!({
                    "name": name,
                    "kind": e.kind.as_str(),
                    "answers": e.answers,
                    "intents": e.intents,
                    "readActions": e.read_actions,
                    "cli": e.cli,
                    "description": first,
                    "inputSchema": tool.get("inputSchema").cloned().unwrap_or(json!({})),
                })
            } else {
                json!({ "name": name, "kind": e.kind.as_str() })
            })
        })
        .collect();
    tools.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    json!({ "intents": INTENTS, "tools": tools })
}

fn args_line(schema: &Value) -> String {
    let props = schema.get("properties").and_then(Value::as_object);
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut names: Vec<String> = props
        .map(|p| {
            p.keys()
                .map(|k| {
                    if required.contains(&k.as_str()) {
                        format!("`{k}`*")
                    } else {
                        format!("`{k}`")
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    if names.is_empty() {
        "—".into()
    } else {
        names.join(", ")
    }
}

/// The picture under each heading of the "Answer tools" page: every docs section shows one
/// (site/tests/docs-screenshots.test.ts), so the generator writes them.
const INTENT_PICTURES: &[(&str, &str, &str)] = &[
    ("activity", "cli-call-log.png", "The call log: the activity a turn records"),
    ("files", "cli-help-files.png", "ax files --help"),
    ("time", "cli-help-history.png", "ax history --help"),
    ("commit", "cli-history-period.png", "ax history today --all lists per day the chats of every folder with their requests and answers, and the commits"),
    ("session", "cli-help-delivery.png", "ax delivery --help"),
    ("memory", "cli-help-memory.png", "ax memory --help"),
    ("notes", "cli-help-notes.png", "ax notes --help"),
    ("code", "cli-help-impact.png", "ax impact --help"),
    ("rules", "cli-help-rules.png", "ax rules --help"),
    ("calls", "cli-logs-tool.png", "ax_logs for one tool: the calls ax recorded"),
    ("status", "cli-status.png", "ax status: the state of the index"),
    ("specs", "cli-help-spec.png", "ax spec --help: specs and plans from a terminal"),
    ("never", "ax-admin-detail-history-thinking.png", "The answer model at work"),
];

fn picture(key: &str) -> String {
    INTENT_PICTURES
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, file, alt)| format!("![{alt}](/screenshots/{file})\n\n"))
        .unwrap_or_default()
}

/// The docs page "Answer tools", written from the catalogue.
pub fn answer_tools_markdown() -> String {
    let catalog = answer_catalog();
    let tools = catalog["tools"].as_array().cloned().unwrap_or_default();
    let mut out = String::from(
        "---\ntitle: Answer tools\ndescription: The read-only ax tools an answer may gather its facts from, per kind of question, with their MCP and CLI forms. Generated from the tool registry.\n---\n\n\
         <!-- Generated by ax-mcp tool_catalog (AX_UPDATE_CATALOG=1 cargo test -p ax-mcp tool_catalog). Do not edit by hand. -->\n\n\
         When you ask ax a question in AX Admin (History, Search, Ask ax), ax routes it to the kinds of question it can answer and gathers the facts with these tools. Only **fact sources** are called: tools that read. A tool with an `action` is called only with the actions listed. Tools that write or change something (**actions**) and an agent's own tools (**internal**) are never called to answer a question. The answer model only words what these tools returned, and ax drops anything the facts do not hold.\n\n\
         Every MCP tool is also on the command line as `ax tool <name> --args '<json>'`; the dedicated command is listed where there is one. Arguments marked * are required.\n",
    );
    for intent in INTENTS {
        out.push_str(&format!("\n## {intent}\n\n{}| MCP tool | Answers questions about | Actions | CLI | Arguments |\n|---|---|---|---|---|\n", picture(intent)));
        for t in tools.iter().filter(|t| {
            t["kind"] == "fact"
                && t["intents"]
                    .as_array()
                    .is_some_and(|i| i.iter().any(|x| x == intent))
        }) {
            let actions = t["readActions"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "—".into());
            let cli = t["cli"]
                .as_str()
                .map(|c| format!("`{c}`, "))
                .unwrap_or_default();
            out.push_str(&format!(
                "| `{}` | {} | {} | {}`ax tool {}` | {} |\n",
                t["name"].as_str().unwrap_or(""),
                t["answers"].as_str().unwrap_or(""),
                actions,
                cli,
                t["name"].as_str().unwrap_or(""),
                args_line(&t["inputSchema"]),
            ));
        }
    }
    let list = |kind: &str| {
        tools
            .iter()
            .filter(|t| t["kind"] == kind)
            .filter_map(|t| t["name"].as_str())
            .map(|n| format!("`{n}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    out.push_str(&format!("\n## Never called to answer\n\n{}**Actions** (they write or change): {}.\n\n**Internal** (an agent's own loop or the answer path): {}.\n", picture("never"), list("action"), list("internal")));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// The `ax_*` names a text holds, whole: `ax_tool` is not found in
    /// `ax_tool_economics`.
    fn tool_names_in(text: &str) -> std::collections::BTreeSet<String> {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|word| word.starts_with("ax_"))
            .map(str::to_string)
            .collect()
    }

    fn files_below(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                files_below(&path, out);
            } else {
                out.push(path);
            }
        }
    }

    /// A seeded rule, skill or bootstrap may tell an agent to call a tool that
    /// the default list leaves out. It then also names `ax_tool`, the way to
    /// such a tool: an agent that can only call what its client lists would
    /// otherwise be told to do what it cannot.
    #[test]
    fn seeded_text_that_names_an_unlisted_tool_names_ax_tool() {
        let listed = crate::tool_filter::resolve_tool_allowlist_from(None);
        let unlisted: std::collections::BTreeSet<String> = registry()
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .filter(|name| !crate::tool_filter::tool_allowed(name, &listed))
            .collect();
        assert!(unlisted.contains("ax_ship") && !unlisted.contains("ax_tool"));

        let templates = repo().join("crates/ax-policy/templates");
        let mut files = Vec::new();
        files_below(&templates, &mut files);
        assert!(files.len() > 40, "the seeded templates: {}", files.len());
        let mut naming = 0;
        let mut silent = Vec::new();
        for path in files {
            // A template that is no text names no tool.
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let names = tool_names_in(&text);
            let outside: Vec<&String> = names.intersection(&unlisted).collect();
            if outside.is_empty() {
                continue;
            }
            naming += 1;
            if !names.contains("ax_tool") {
                let rel = path.strip_prefix(&templates).unwrap_or(&path);
                silent.push(format!("{}: {outside:?}", rel.display()));
            }
        }
        assert!(
            naming >= 10,
            "templates that name an unlisted tool: {naming}"
        );
        assert!(
            silent.is_empty(),
            "these seeded files name a tool outside the default list and not `ax_tool`: {silent:#?}"
        );
    }

    #[test]
    fn every_registered_tool_is_classified() {
        let missing: Vec<String> = registry()
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .filter(|n| entry(n).is_none())
            .collect();
        assert!(
            missing.is_empty(),
            "classify these tools in tool_catalog.rs: {missing:?}"
        );
    }

    #[test]
    fn every_fact_source_says_what_it_answers_and_for_which_intent() {
        let names: Vec<String> = registry()
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .collect();
        for e in CATALOG.iter().filter(|e| e.kind == Kind::Fact) {
            assert!(!e.answers.is_empty(), "{} has no description", e.name);
            assert!(!e.intents.is_empty(), "{} serves no intent", e.name);
            assert!(
                e.intents.iter().all(|i| INTENTS.contains(i)),
                "{}: unknown intent",
                e.name
            );
            assert!(
                names.contains(&e.name.to_string()),
                "{} is not a registered tool",
                e.name
            );
            let tool = registry()
                .into_iter()
                .find(|t| t["name"] == e.name)
                .unwrap();
            let actions: Vec<String> = tool["inputSchema"]["properties"]["action"]["enum"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if !actions.is_empty() && !ACTION_ONLY_WRITES.contains(&e.name) {
                assert!(
                    !e.read_actions.is_empty(),
                    "{} has actions; list the ones that only read",
                    e.name
                );
                assert!(
                    e.read_actions
                        .iter()
                        .all(|a| actions.contains(&a.to_string())),
                    "{}: read action not in its schema",
                    e.name
                );
            }
        }
        for intent in INTENTS {
            assert!(
                CATALOG
                    .iter()
                    .any(|e| e.kind == Kind::Fact && e.intents.contains(intent)),
                "no tool answers {intent}"
            );
        }
        assert!(
            CATALOG
                .iter()
                .filter(|e| e.kind != Kind::Fact)
                .all(|e| e.intents.is_empty()),
            "only fact sources serve intents"
        );
    }

    /// The generated catalogue (AX Admin) and docs page are current. AX_UPDATE_CATALOG=1 writes them.
    #[test]
    fn generated_catalogue_and_docs_are_current() {
        let json_path = repo().join("crates/ax-admin/web-ui/src/generated/answerTools.json");
        let docs_path = repo().join("site/src/content/docs/reference/answer-tools.md");
        let json = format!(
            "{}\n",
            serde_json::to_string_pretty(&answer_catalog()).unwrap()
        );
        let docs = answer_tools_markdown();
        if std::env::var("AX_UPDATE_CATALOG").is_ok() {
            std::fs::create_dir_all(json_path.parent().unwrap()).unwrap();
            std::fs::write(&json_path, &json).unwrap();
            std::fs::write(&docs_path, &docs).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(&json_path).unwrap_or_default(),
            json,
            "run: AX_UPDATE_CATALOG=1 cargo test -p ax-mcp tool_catalog"
        );
        assert_eq!(
            std::fs::read_to_string(&docs_path).unwrap_or_default(),
            docs,
            "run: AX_UPDATE_CATALOG=1 cargo test -p ax-mcp tool_catalog"
        );
    }
}

//! Transport-independent operating workflows (P03.B).
//!
//! Two layers:
//!
//! 1. [`WORKFLOWS`]: each workflow as data. A [`Step`] carries a neutral
//!    intent and, where one exists, the operation that carries it out, named
//!    by its capability id in `ax_capability::CAPABILITIES`. [`render`] turns
//!    a workflow into text for one [`Transport`], resolving each operation
//!    through [`super::reference::invocation`]; an operation the transport
//!    does not offer is stated as an exception, never invented.
//! 2. The shared prose fragments the seeded surfaces embed verbatim (the
//!    memory, directive capture and offline procedures, and the turn-start,
//!    CLI-fallback and mode sentences). They are macros so the IDE blocks in
//!    `crate::ide_seed` can stay `const &str` built with `concat!`, and consts
//!    for every other caller. Each fragment is written once, here.

use super::{reference, Transport};

/// One step of a workflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// What the agent does and why, without naming a transport.
    pub intent: &'static str,
    /// The capability id that carries the step out, when one does.
    pub operation: Option<&'static str>,
}

/// One operating workflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Workflow {
    pub id: &'static str,
    pub title: &'static str,
    pub steps: &'static [Step],
}

const fn op(intent: &'static str, operation: &'static str) -> Step {
    Step {
        intent,
        operation: Some(operation),
    }
}

const fn note(intent: &'static str) -> Step {
    Step {
        intent,
        operation: None,
    }
}

pub const TURN_START: Workflow = Workflow {
    id: "turn_start",
    title: "Turn start",
    steps: &[
        op(
            "Start every turn with preflight, exactly once and before all other work, passing the user prompt and the open or changed files. It returns the matched rules, skills, memories and the latest capabilities.",
            "ax_preflight",
        ),
        op(
            "If preflight delivered no policy inject, load the startup skill once.",
            "ax_skill",
        ),
        op(
            "At session start, check the index and the ax version; when either is stale, tell the user and suggest an upgrade or a re-index.",
            "ax_status",
        ),
    ],
};

pub const STRUCTURAL_EXPLORATION: Workflow = Workflow {
    id: "structural_exploration",
    title: "Explore the code graph before Grep/Read",
    steps: &[
        op(
            "For a structural question (how code works, call paths, dependencies, architecture), ask the code graph first, before a broad text search or file read.",
            "ax_explore",
        ),
        op("Look up a symbol by name.", "ax_search"),
        op(
            "Read one symbol's full source with its direct callers and callees instead of reading its file.",
            "ax_node",
        ),
        op(
            "When a reply was cut and names a cache id, read the rest by that id.",
            "ax_expand",
        ),
        op(
            "Before changing code, check what the change affects.",
            "ax_impact",
        ),
        note("Treat source returned by the graph as already read; read a file only when the graph does not index it or right before you edit it."),
    ],
};

pub const GUARD_BEFORE_WRITE: Workflow = Workflow {
    id: "guard_before_write",
    title: "Guard before write",
    steps: &[
        op(
            "Before writing or deleting a project file while CRITICAL rules exist, ask the policy guard and follow its answer.",
            "ax_guard",
        ),
        op(
            "After edits, refresh the index so later graph answers see them.",
            "ax_sync",
        ),
    ],
};

pub const MEMORY: Workflow = Workflow {
    id: "memory",
    title: "Memory",
    steps: &[
        op(
            "Keep working notes for this chat in the session; they do not go into the vault.",
            "ax_session",
        ),
        op(
            "Store a durable decision, fix, or convention as a memory with a trigger name.",
            "ax_remember",
        ),
        op(
            "Before re-deriving, recall that trigger name by cue. When the user names a trigger, recall it before exploring. Free-text recall is the fallback.",
            "ax_recall",
        ),
        op(
            "For old graph changes, logs, or past turns, use archive depth on recall and on history; preflight does not contain those hits.",
            "ax_history",
        ),
        op(
            "Confirm a candidate long-term memory; the old engram stays.",
            "ax_remember",
        ),
    ],
};

pub const DIRECTIVE_CAPTURE_WORKFLOW: Workflow = Workflow {
    id: "directive_capture",
    title: "Directive capture",
    steps: &[
        op(
            "When the user states a durable rule (always, never, you must, @rule, je moet, altijd, nooit, voortaan), preflight flags it and returns a ready capture proposal with questions.",
            "ax_preflight",
        ),
        op(
            "Ask the proposal's questions, then save the rule only after the user confirms. The first save bootstraps a project without policy. Never ignore such a directive.",
            "ax_policy_capture",
        ),
    ],
};

pub const CONTINUITY: Workflow = Workflow {
    id: "continuity",
    title: "Session and turn continuity",
    steps: &[
        op(
            "Pass the session id that preflight reports to every ax call in this chat, on every transport, so one chat stays one session.",
            "ax_preflight",
        ),
        op(
            "Record durable facts, files, symbols, decisions and open questions in the working context; compact, fork or hand off the session when needed.",
            "ax_session",
        ),
        op(
            "Keep the chat transcript, documents and checkpointed tasks in durable storage.",
            "ax_durable",
        ),
        note("When you switch transport (MCP, CLI, REST), keep the agent, session and turn ids you already have; a new transport never starts a new session or turn."),
        note("Offline events carry the same session, turn, spec, plan and step ids; prefix an id you invent with `offline:`."),
    ],
};

pub const OFFLINE_FALLBACK: Workflow = Workflow {
    id: "offline_fallback",
    title: "Fallback and offline",
    steps: &[
        note("When MCP is unreachable, continue through the CLI at full functionality and state `Mode: CLI`; state `Mode: DEGRADED` only when a capability fails through both."),
        note("When no transport works (not MCP, not the CLI, and not REST, which counts only where a remote ax host is configured) and the offline transport is not forbidden, write each decision, lesson, plan step, test result or session note as an offline event with a ready marker under `.ax/offline/pending/`, following `.ax/offline/protocol.md`."),
        note("Never use a transport the project or machine configuration forbids; preflight and `ax status` name the forbidden transports and the order that applies."),
        op(
            "ax imports each offline event once when it runs again.",
            "ax_offline",
        ),
        note("A policy or authorization refusal is a stop, never a reason to fall back to another transport."),
    ],
};

pub const EVIDENCE: Workflow = Workflow {
    id: "evidence",
    title: "Evidence",
    steps: &[
        note("Report only what a tool returned or a command you ran showed, and cite the source records (file and line, memory id, turn id)."),
        note("Never invent token or cost numbers; use measured values or mark them unknown."),
        op(
            "After implementation, check the approved spec again before calling the work done.",
            "ax_specs",
        ),
    ],
};

/// Every workflow, in the order an agent meets them in a turn.
pub static WORKFLOWS: &[Workflow] = &[
    TURN_START,
    STRUCTURAL_EXPLORATION,
    GUARD_BEFORE_WRITE,
    MEMORY,
    DIRECTIVE_CAPTURE_WORKFLOW,
    CONTINUITY,
    OFFLINE_FALLBACK,
    EVIDENCE,
];

/// The workflow with this id.
pub fn get(id: &str) -> Option<&'static Workflow> {
    WORKFLOWS.iter().find(|w| w.id == id)
}

/// One workflow as a numbered Markdown list for `transport`. Each operation is
/// resolved through [`reference::invocation`]; one the transport does not
/// offer is named as an exception. Deterministic: the same input gives the
/// same text.
pub fn render(workflow: &Workflow, transport: Transport) -> String {
    let mut out = format!("**{}**\n\n", workflow.title);
    for (n, step) in workflow.steps.iter().enumerate() {
        out.push_str(&format!("{}. {}", n + 1, step.intent));
        if let Some(id) = step.operation {
            match reference::invocation(id, transport) {
                Some(invocation) => out.push_str(&format!(" Use: {invocation}")),
                None => out.push_str(&format!(
                    " (Exception: `{id}` is not available over {}.)",
                    transport.label()
                )),
            }
        }
        out.push('\n');
    }
    out
}

/// Every workflow for `transport`, separated by blank lines.
pub fn render_all(transport: Transport) -> String {
    WORKFLOWS
        .iter()
        .map(|w| render(w, transport))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The turn order (turn start, exploration, guard) for `transport`.
pub fn turn_order(transport: Transport) -> String {
    [&TURN_START, &STRUCTURAL_EXPLORATION, &GUARD_BEFORE_WRITE]
        .iter()
        .map(|w| render(w, transport))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The memory procedure for `transport`.
///
/// MCP gives [`MEMORY_PROCEDURE`] (MCP tools with their CLI equivalents, as
/// every MCP-mode surface teaches it), CLI gives [`MEMORY_PROCEDURE_CLI`],
/// and REST, which has no fixed sentence, the rendered [`MEMORY`] workflow.
pub fn memory_procedure(transport: Transport) -> String {
    match transport {
        Transport::Mcp => MEMORY_PROCEDURE.to_string(),
        Transport::Cli => MEMORY_PROCEDURE_CLI.to_string(),
        Transport::Rest => render(&MEMORY, transport),
    }
}

/// The offline procedure. It is the same for every transport: it applies
/// exactly when no transport works.
pub const fn offline_procedure() -> &'static str {
    OFFLINE_PROCEDURE
}

/// The directive capture procedure for `transport`.
pub fn directive_capture(transport: Transport) -> String {
    match transport {
        Transport::Mcp => DIRECTIVE_CAPTURE.to_string(),
        Transport::Cli => DIRECTIVE_CAPTURE_CLI.to_string(),
        Transport::Rest => render(&DIRECTIVE_CAPTURE_WORKFLOW, transport),
    }
}

/// Placeholder for [`memory_procedure`] in a template.
pub const MEMORY_PROCEDURE_PLACEHOLDER: &str = "{{ax:memory_procedure}}";
/// Placeholder for [`offline_procedure`] in a template.
pub const OFFLINE_PROCEDURE_PLACEHOLDER: &str = "{{ax:offline_procedure}}";
/// Placeholder for [`directive_capture`] in a template.
pub const DIRECTIVE_CAPTURE_PLACEHOLDER: &str = "{{ax:directive_capture}}";
/// Placeholder for the generated tool reference of the template's transport
/// ([`reference::tool_reference`], always-built tools only).
pub const TOOL_REFERENCE_PLACEHOLDER: &str = "{{ax:tool_reference}}";
/// Placeholder for the generated CLI lifecycle line
/// ([`reference::cli_lifecycle`]).
pub const CLI_LIFECYCLE_PLACEHOLDER: &str = "{{ax:cli_lifecycle}}";

/// Fill the shared-fragment placeholders of a template for `transport`.
/// Text without placeholders comes back unchanged. Generated lists use the
/// always-built tools only, so a seeded file reads the same whatever
/// optional features this ax was built with.
pub fn expand(template: &str, transport: Transport) -> String {
    let mut out = template.to_string();
    if out.contains(TOOL_REFERENCE_PLACEHOLDER) {
        out = out.replace(
            TOOL_REFERENCE_PLACEHOLDER,
            reference::tool_reference(transport, &reference::no_features).trim_end(),
        );
    }
    if out.contains(CLI_LIFECYCLE_PLACEHOLDER) {
        out = out.replace(CLI_LIFECYCLE_PLACEHOLDER, &reference::cli_lifecycle());
    }
    if out.contains(MEMORY_PROCEDURE_PLACEHOLDER) {
        out = out.replace(MEMORY_PROCEDURE_PLACEHOLDER, &memory_procedure(transport));
    }
    if out.contains(OFFLINE_PROCEDURE_PLACEHOLDER) {
        out = out.replace(OFFLINE_PROCEDURE_PLACEHOLDER, offline_procedure());
    }
    if out.contains(DIRECTIVE_CAPTURE_PLACEHOLDER) {
        out = out.replace(DIRECTIVE_CAPTURE_PLACEHOLDER, &directive_capture(transport));
    }
    out
}

// ---------------------------------------------------------------------------
// Shared prose fragments. Macros so `concat!` can embed them in `const`
// blocks; the consts below are the same text for every other caller.
// ---------------------------------------------------------------------------

/// Turn start, MCP mode.
macro_rules! turn_start_text {
    () => {
        "Call `ax_preflight` exactly once per turn **before all other work** whenever the ax MCP server is available."
    };
}
pub(crate) use turn_start_text;

/// Where the MCP server's name differs between clients (finding P01-F311).
macro_rules! server_name_text {
    () => {
        "Clients register the server as `ax`; Cursor lists it as `user-ax`."
    };
}
pub(crate) use server_name_text;

/// The memory procedure, MCP tools with their CLI equivalents.
macro_rules! memory_procedure_text {
    () => {
        "Working notes for this chat stay in `ax_session` / `ax session`. They do not go into the vault. A durable decision, fix, or convention is `ax_remember` / `ax remember` with a trigger name (`triggers` / `--trigger`). Before re-deriving, fetch that name with `ax_recall` `cue` / `ax recall --cue`. If the user names a trigger, that fetch comes before explore. Free-text recall is the fallback. Questions about old graph changes, logs, or past turns use `depth=archive` on `ax_recall` / `ax recall` and on `ax_history` / `ax history`. Preflight will not contain those hits. A candidate long-term memory is confirmed with `ax_remember` `action=confirm` / `ax remember --confirm`. The old engram stays."
    };
}
pub(crate) use memory_procedure_text;

/// Directive capture, MCP mode with the CLI alternative.
macro_rules! directive_capture_text {
    () => {
        r#"When the user states a durable rule — `je moet`, `altijd`, `nooit`, `voortaan`, `always`, `never`, `you must`, `@rule` — persist it. `ax_preflight` returns `directiveDetected` + a ready `captureProposal`; ask the questions it lists, then call `ax_policy_capture(action="save", rule)` (or CLI `ax policy capture --yes` after confirm) after the user confirms. This works even if the project has no policy yet (the first save bootstraps it). Never silently ignore such a directive."#
    };
}
pub(crate) use directive_capture_text;

/// The approved-spec rule.
macro_rules! spec_text {
    () => {
        "The approved spec is the agreement. Store a finished plan as a draft and do not treat capture as approval. Do not rewrite an approved spec because code drifted; record a draft and wait for review. A bound turn receives the spec id, approved revision, and hash from preflight. After implementation, check the spec again before calling the work done."
    };
}
pub(crate) use spec_text;

/// Capability discovery through preflight.
macro_rules! capability_discovery_text {
    () => {
        "ax is actively developed. Do not rely on cached knowledge of ax features — `ax_preflight` returns the latest capabilities, rules, and skills each call. Use any new tools or rules it returns."
    };
}
pub(crate) use capability_discovery_text;

/// Index and version freshness at session start.
macro_rules! version_freshness_text {
    () => {
        "Call `ax_status` at session start. If the index is stale or a newer version exists, warn the user and suggest `ax upgrade` or re-index."
    };
}
pub(crate) use version_freshness_text;

/// The CLI equivalents an MCP-mode agent falls back to.
macro_rules! cli_fallback_text {
    () => {
        "Prefer MCP when connected. When MCP is unavailable or the project is CLI-only, use CLI equivalents — do not skip the workflow: `ax preflight` (or `ax turn begin`), `ax explore` / `ax query` / `ax node`, `ax policy guard <path>`, `ax policy capture` / `ax policy skill`, `ax session` / `ax turn`, `ax sync`, `ax remember --trigger` / `ax recall --cue` / `ax history --depth archive` / `ax remember --confirm`. See `.agents/skills/ax-cli/SKILL.md` when present. Any MCP tool is `ax tool <name> --args '<json>'` (`ax tool --list`). Every CLI call joins a registered session (its id is in `<ax_chat session=…>`), so logging, sessions and turns fill as they do over MCP; keep one chat in one session with `--session <id>` or `AX_SESSION=<id>`, `ax preflight` also closes the previous turn, writing its memory, and opens the next; `ax turn finish --outcome-stdin` adds the outcome."
    };
}
pub(crate) use cli_fallback_text;

/// Transport is not function: which mode to state.
macro_rules! transport_mode_text {
    () => {
        "MCP unreachable is a transport problem, not a degradation: report `ax MCP unreachable: [error]` once, state `Mode: CLI`, and continue with the CLI equivalents at full functionality. State `Mode: DEGRADED` only when a required ax capability fails through both MCP and CLI (the `ax` executable cannot be found, or the CLI command itself errors); `ax doctor --capabilities` shows which."
    };
}
pub(crate) use transport_mode_text;

/// The fallback when no transport works (MCP, then the CLI, then REST where a
/// remote ax host is configured): write offline events
/// (AX Resilient Memory, `crates/ax-offline`). Self-contained, so an agent
/// can follow it without reaching ax.
macro_rules! offline_procedure_text {
    () => {
        r#"**No transport works:** If neither the ax MCP tools nor the `ax` command (the CLI) work, and REST is not configured (no remote ax host) or does not answer either, keep the work as offline events instead of losing it. Read `.ax/offline/protocol.md` when it exists. Take `project_id` from `.ax/offline/manifest.json` (use `offline:unresolved-project` when it is missing or null). For each decision, lesson, plan step, test result you actually ran, or session note, create `.ax/offline/pending/<uuid>.json` with `"protocol": "ax.offline"`, `"schema_version": 1`, `"event_id": "<uuid>"`, `"event_type"` (for example `decision.recorded`), `"publication": "marker"`, `project_id`, `"stream_id": "offline:<agent>-<random>"`, `"sequence"` counting from 0, `"source": {"agent": "<agent>"}` and `payload` (`body` for a decision), then create `.ax/offline/pending/<uuid>.ready.json` with `{"protocol": "ax.offline.ready", "schema_version": 1, "event_id": "<uuid>"}`. Reuse the session, turn, spec, plan and step ids you have; prefix an id you invent with `offline:`. Never put credentials in an event and never edit a published one. Report `AX: OFFLINE` once; if the folder cannot be written, report `AX: UNPERSISTED`. A policy or authorization refusal is `AX: BLOCKED` and never a reason to fall back. ax imports each event once when it runs again."#
    };
}
pub(crate) use offline_procedure_text;

/// Turn start, MCP mode.
pub const TURN_START_SENTENCE: &str = turn_start_text!();
/// How clients name the MCP server.
pub const SERVER_NAME_SENTENCE: &str = server_name_text!();
/// The memory procedure every MCP-mode surface teaches, verbatim.
pub const MEMORY_PROCEDURE: &str = memory_procedure_text!();
/// The memory procedure every CLI-only surface teaches, verbatim.
pub const MEMORY_PROCEDURE_CLI: &str = "Working notes for this chat stay in `ax session`. They do not go into the vault. A durable decision, fix, or convention is `ax remember --trigger <name>`. Before re-deriving, fetch that name with `ax recall --cue <name>`. If the user names a trigger, that fetch comes before explore. Free-text recall is the fallback. Questions about old graph changes, logs, or past turns use `--depth archive` on `ax recall` and `ax history`. Preflight will not contain those hits. A candidate long-term memory is confirmed with `ax remember --confirm <id>`. The old engram stays.";
/// Directive capture, MCP mode.
pub const DIRECTIVE_CAPTURE: &str = directive_capture_text!();
/// Directive capture, CLI only.
pub const DIRECTIVE_CAPTURE_CLI: &str = "When the user states a durable rule — `je moet`, `altijd`, `nooit`, `voortaan`, `always`, `never`, `you must`, `@rule` — persist it. `ax preflight` flags it and returns a ready capture proposal; ask the questions it lists, then run `ax policy capture --yes` only after the user confirms. This works even if the project has no policy yet (the first save bootstraps it). Never silently ignore such a directive.";
/// The approved-spec rule.
pub const SPEC_SENTENCE: &str = spec_text!();
/// Capability discovery through preflight.
pub const CAPABILITY_DISCOVERY_SENTENCE: &str = capability_discovery_text!();
/// Index and version freshness.
pub const VERSION_FRESHNESS_SENTENCE: &str = version_freshness_text!();
/// The CLI equivalents for MCP-mode agents.
pub const CLI_FALLBACK_SENTENCE: &str = cli_fallback_text!();
/// Which mode to state when a transport fails.
pub const TRANSPORT_MODE_SENTENCE: &str = transport_mode_text!();
/// The offline procedure every bootstrap surface teaches, verbatim.
pub const OFFLINE_PROCEDURE: &str = offline_procedure_text!();

/// Key sentence every seeded ax bootstrap and the MCP server instructions share.
pub const CONVERSATION_CACHE_SENTENCE: &str =
    "A repeated graph call in this conversation returns a short `[ax cache hit]` reference";

/// Key sentence of the working-context procedure.
pub const WORKING_CONTEXT_SENTENCE: &str =
    "Record a durable fact, file, symbol, decision, or open question with `ax_session`";

/// Key sentence of session continuity.
pub const SESSION_ID_SENTENCE: &str =
    "Pass the `session` id from `<ax_chat>` to every ax call in this chat";

/// Every shared fragment, by name, for checks over all of them.
pub const FRAGMENTS: &[(&str, &str)] = &[
    ("turn start", TURN_START_SENTENCE),
    ("server name", SERVER_NAME_SENTENCE),
    ("memory procedure", MEMORY_PROCEDURE),
    ("memory procedure (CLI)", MEMORY_PROCEDURE_CLI),
    ("directive capture", DIRECTIVE_CAPTURE),
    ("directive capture (CLI)", DIRECTIVE_CAPTURE_CLI),
    ("spec", SPEC_SENTENCE),
    ("capability discovery", CAPABILITY_DISCOVERY_SENTENCE),
    ("version freshness", VERSION_FRESHNESS_SENTENCE),
    ("CLI fallback", CLI_FALLBACK_SENTENCE),
    ("transport mode", TRANSPORT_MODE_SENTENCE),
    ("offline procedure", OFFLINE_PROCEDURE),
    ("conversation cache", CONVERSATION_CACHE_SENTENCE),
    ("working context", WORKING_CONTEXT_SENTENCE),
    ("session id", SESSION_ID_SENTENCE),
];

/// The MCP tool names a text writes in backticks (`` `ax_name` `` or
/// `` `ax_name(…)` ``), in order of appearance. Names inside angle brackets,
/// such as `<ax_chat>`, are tags, not tools, and are not returned.
pub fn backticked_tool_names(text: &str) -> Vec<&str> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .filter_map(|code| {
            let rest = code.strip_prefix("ax_")?;
            let len = rest
                .find(|c: char| !(c.is_ascii_lowercase() || c == '_'))
                .unwrap_or(rest.len());
            (len > 0).then_some(&code[..3 + len])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_operation_a_workflow_names_is_in_the_registry() {
        for workflow in WORKFLOWS {
            assert!(!workflow.steps.is_empty(), "{}: no steps", workflow.id);
            for step in workflow.steps {
                assert!(
                    !step.intent.trim().is_empty(),
                    "{}: empty intent",
                    workflow.id
                );
                if let Some(id) = step.operation {
                    assert!(
                        ax_capability::get(id).is_some(),
                        "{}: `{id}` is not in ax_capability::CAPABILITIES",
                        workflow.id
                    );
                }
            }
        }
    }

    #[test]
    fn every_tool_a_shared_fragment_names_is_in_the_registry() {
        for (name, text) in FRAGMENTS {
            for id in backticked_tool_names(text) {
                assert!(
                    ax_capability::get(id).is_some(),
                    "{name}: `{id}` is not in ax_capability::CAPABILITIES"
                );
            }
        }
    }

    #[test]
    fn the_spec_workflows_are_all_present_once() {
        let ids: Vec<&str> = WORKFLOWS.iter().map(|w| w.id).collect();
        for id in [
            "turn_start",
            "structural_exploration",
            "guard_before_write",
            "memory",
            "directive_capture",
            "continuity",
            "offline_fallback",
            "evidence",
        ] {
            assert_eq!(ids.iter().filter(|i| **i == id).count(), 1, "{id}");
            assert!(get(id).is_some(), "{id}");
        }
    }

    #[test]
    fn the_memory_sentence_names_every_operation_of_the_memory_workflow() {
        for step in MEMORY.steps {
            let id = step.operation.unwrap();
            assert!(MEMORY_PROCEDURE.contains(&format!("`{id}`")), "{id}");
        }
        for needle in ["--trigger", "--cue", "--depth archive", "--confirm"] {
            assert!(MEMORY_PROCEDURE_CLI.contains(needle), "{needle}");
        }
        for needle in ["`triggers`", "`cue`", "`depth=archive`", "`action=confirm`"] {
            assert!(MEMORY_PROCEDURE.contains(needle), "{needle}");
        }
    }

    #[test]
    fn cli_fragments_name_no_mcp_tool() {
        for text in [MEMORY_PROCEDURE_CLI, DIRECTIVE_CAPTURE_CLI] {
            assert!(backticked_tool_names(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn procedures_resolve_per_transport() {
        assert_eq!(memory_procedure(Transport::Mcp), MEMORY_PROCEDURE);
        assert_eq!(memory_procedure(Transport::Cli), MEMORY_PROCEDURE_CLI);
        assert_eq!(directive_capture(Transport::Mcp), DIRECTIVE_CAPTURE);
        assert_eq!(directive_capture(Transport::Cli), DIRECTIVE_CAPTURE_CLI);
        assert_eq!(offline_procedure(), OFFLINE_PROCEDURE);
    }

    #[test]
    fn expand_fills_every_placeholder() {
        let template = format!(
            "a {MEMORY_PROCEDURE_PLACEHOLDER}\n\n{DIRECTIVE_CAPTURE_PLACEHOLDER}\n\n{OFFLINE_PROCEDURE_PLACEHOLDER}\n"
        );
        let cli = expand(&template, Transport::Cli);
        assert!(!cli.contains("{{ax:"), "{cli}");
        assert!(cli.contains(MEMORY_PROCEDURE_CLI));
        assert!(cli.contains(DIRECTIVE_CAPTURE_CLI));
        assert!(cli.contains(OFFLINE_PROCEDURE));
        let mcp = expand(&template, Transport::Mcp);
        assert!(mcp.contains(MEMORY_PROCEDURE) && mcp.contains(DIRECTIVE_CAPTURE));
        assert_eq!(expand("plain text", Transport::Cli), "plain text");

        let lists = format!("{TOOL_REFERENCE_PLACEHOLDER}\n\n{CLI_LIFECYCLE_PLACEHOLDER}\n");
        for transport in Transport::ALL {
            let text = expand(&lists, transport);
            assert!(!text.contains("{{ax:"), "{text}");
            assert!(text.contains(
                reference::tool_reference(transport, &reference::no_features).trim_end()
            ));
            assert!(text.contains(&reference::cli_lifecycle()));
        }
    }

    #[test]
    fn the_offline_condition_names_every_transport() {
        // P03-R05-F08: offline is the step after MCP, the CLI and REST.
        let note = OFFLINE_FALLBACK.steps[1].intent;
        for needle in ["MCP", "CLI", "REST"] {
            assert!(note.contains(needle), "{needle}: {note}");
            assert!(OFFLINE_PROCEDURE.contains(needle), "{needle}");
        }
        assert!(!OFFLINE_PROCEDURE.contains("No MCP and no CLI"));
        // OD-15: a configured prohibition holds for the spool as well.
        assert!(
            note.contains("the offline transport is not forbidden"),
            "{note}"
        );
        assert!(
            OFFLINE_FALLBACK
                .steps
                .iter()
                .any(|s| s.intent.starts_with("Never use a transport")
                    && s.intent.contains("`ax status`")),
            "the forbidden-transport rule"
        );
    }

    #[test]
    fn render_names_every_step_and_is_deterministic() {
        for transport in Transport::ALL {
            for workflow in WORKFLOWS {
                let text = render(workflow, transport);
                assert_eq!(text, render(workflow, transport));
                assert!(text.starts_with(&format!("**{}**", workflow.title)));
                for step in workflow.steps {
                    assert!(text.contains(step.intent), "{}", workflow.id);
                }
            }
            assert_eq!(render_all(transport), render_all(transport));
        }
    }

    #[test]
    fn backticked_tool_names_skip_tags_and_keep_call_syntax() {
        assert_eq!(
            backticked_tool_names("`ax_policy_capture(action=\"save\")` and `<ax_chat>` and `ax remember` and `ax_recall`"),
            vec!["ax_policy_capture", "ax_recall"]
        );
    }

    #[test]
    fn no_fragment_carries_ax_repository_governance() {
        for (name, text) in FRAGMENTS {
            for needle in ["Pink Gate", "rebase checkpoint", "phase boundary"] {
                assert!(!text.contains(needle), "{name}: {needle}");
            }
        }
        for workflow in WORKFLOWS {
            for step in workflow.steps {
                assert!(!step.intent.contains("Pink Gate"), "{}", workflow.id);
            }
        }
    }
}

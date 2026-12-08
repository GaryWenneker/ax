//! Managed instruction sections with an audience (spec P03.F, ADR-010):
//! the transport fallback order, session and turn continuity, evidence, and
//! the ax repository's own governance.
//!
//! The fallback order is generated from [`Transport::ALL`] and the
//! transport references (discovery method, invocation, error codes); it
//! holds no hand-written invocation. Continuity and evidence reuse the
//! workflows in [`super::workflow`]. The governance section is
//! [`Audience::Internal`]: [`managed_sections`] renders it only for a
//! project that opted in ([`super::audience`]).

use ax_capability::actions::{ActionSpec, RemoteGrant, LEARNED_MEMORY_ACTIONS};
use ax_capability::deferred::DEFERRED_ERROR;
use ax_capability::{DeferredOperation, ErrorCode, DEFERRED_OPERATIONS, UNSUPPORTED_OPERATIONS};

use super::audience::{Audience, Audiences};
use super::{reference, workflow, Transport};

/// The operation the fallback steps show as their example call.
pub const FALLBACK_EXAMPLE: &str = "ax_preflight";

/// Failures that stop an operation on every transport: switching transport
/// or spooling offline would only work around them.
pub const REFUSALS: [ErrorCode; 4] = [
    ErrorCode::Unauthenticated,
    ErrorCode::Unauthorised,
    ErrorCode::Prohibited,
    ErrorCode::Disabled,
];

/// The failure that means "this transport cannot serve now" and lets the
/// next step take over.
pub const FALLBACK_TRIGGER: ErrorCode = ErrorCode::Unavailable;

/// Where the offline procedure lives in a project.
pub const OFFLINE_PROTOCOL_PATH: &str = ".ax/offline/protocol.md";

/// The label of the last fallback step (after every transport).
pub const OFFLINE_STEP: &str = "Offline spool";

/// The rule that a configured `transports` restriction wins over the default
/// order (OD-15). Preflight and `ax status` report the restriction; the
/// seeded text cannot know it, so it says where to look.
pub const CONFIGURED_TRANSPORTS: &str = "This is the default order. A `transports` setting in the project's `ax.json` or the machine's `~/.ax/config.json` may forbid transports or change the order: never use a forbidden transport, not even the offline spool. Preflight and `ax status` name the forbidden transports and the order that applies.";

fn codes(list: &[ErrorCode]) -> String {
    list.iter()
        .map(|c| format!("`{}`", c.as_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// How an agent discovers what a transport offers, in the words of the
/// transport reference, for a build without optional features.
pub fn discovery_hint(transport: Transport) -> String {
    discovery_hint_for(transport, &reference::no_features)
}

/// [`discovery_hint`] for these features: a registry REST route's OpenAPI
/// document is named only when the route's feature is on.
pub fn discovery_hint_for(transport: Transport, feature_enabled: &dyn Fn(&str) -> bool) -> String {
    match transport {
        Transport::Mcp => format!("`{}`", reference::mcp::LIST_METHOD),
        Transport::Cli => format!("`{}`", reference::cli::LIST_COMMAND),
        Transport::Rest => {
            // P12 decision 9: the discovery route of `ax_capabilities` and
            // the OpenAPI document first, then `tools/list` on the MCP route.
            let mut hints: Vec<String> = Vec::new();
            if let Some(rest) = ax_capability::get(reference::cli::CAPABILITIES_TOOL)
                .filter(|c| reference::feature_on(c, feature_enabled))
                .and_then(|c| c.rest)
            {
                hints.push(format!("`{} {}`", rest.methods.join("|"), rest.path));
            }
            hints.push(format!("`GET {}`", ax_capability::OPENAPI_ROUTE));
            hints.push(format!(
                "`{}` through `POST {}`",
                reference::mcp::LIST_METHOD,
                reference::rest::MCP_ROUTE
            ));
            for cap in ax_capability::CAPABILITIES
                .iter()
                .filter(|c| reference::feature_on(c, feature_enabled))
            {
                if let Some(doc) = cap.rest.and_then(|r| reference::rest::openapi_path(r.path)) {
                    let hint = format!("`GET {doc}` where the host serves it");
                    if !hints.contains(&hint) {
                        hints.push(hint);
                    }
                }
            }
            hints.join(", or ")
        }
    }
}

/// `A`, `A and B`, `A, B and C`.
fn listing(labels: &[&str]) -> String {
    match labels {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// When the fallback step at `position` (0-based) may be taken.
fn condition(position: usize) -> String {
    let earlier: Vec<&str> = Transport::ALL[..position.min(Transport::ALL.len())]
        .iter()
        .map(|t| t.label())
        .collect();
    match earlier.len() {
        0 => "first choice".to_string(),
        1 => format!("only when {} is unavailable or forbidden", earlier[0]),
        _ => format!(
            "only when {} are unavailable or forbidden",
            listing(&earlier)
        ),
    }
}

/// The label of the line that lists how refusals look today.
pub const DENIALS_LABEL: &str = "Refusals look like this today";

/// HTTP refusals of a remote ax host, verbatim from
/// `ax-mcp/src/remote/server.rs` (`error`, `challenge`, the tool gates of
/// `post_request`): the status and the `error` message of the body.
pub const HTTP_DENIALS: &[(u16, &str)] = &[
    (401, "Authentication required"),
    (403, "Access denied"),
    (403, "Origin is not allowed"),
    (403, "Insufficient client scope"),
    (403, "Tool is unavailable remotely"),
    (403, "Remote policy writes must remain project-local"),
    (403, "Remote seeding changes must remain project-local"),
];

/// The tool reply a remote host gives a call that needs the write grant
/// (`isError: true` inside a 200 JSON-RPC reply; `post_request`).
pub const WRITE_GRANT_DENIAL: &str =
    "This tool needs ax:write and an explicit project write grant.";

/// How a refusal looks today (P03-R05-F07). Since P04-R02 the CLI exit
/// status and MCP error data carry the taxonomy code where the cause is
/// known, but these shapes are what an agent still sees. Every one of them
/// is BLOCKED.
pub fn denials_today(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let http: Vec<String> = HTTP_DENIALS
        .iter()
        .map(|(status, message)| format!("{status} `{message}`"))
        .collect();
    let mut out = format!(
        "{DENIALS_LABEL} (not every refusal carries one of the codes above yet), and each is BLOCKED as well: `ax_guard` replies `\"allowed\": false` with `violations` (`ax policy guard <path>` prints them and exits 1); an ax agent hook denies a read or write; a remote ax host answers HTTP {}, or a tool reply with `isError: true` and `{WRITE_GRANT_DENIAL}`",
        http.join(", ")
    );
    if let Some(codes) = reference::intelligence_denials(feature_enabled) {
        out.push_str(&format!(
            "; `ax_intelligence` fails with the error code {codes}"
        ));
    }
    out.push_str(".\n");
    out
}

/// The fallback order MCP → CLI → REST → offline spool, generated from
/// [`Transport::ALL`] and the transport references, for a build without
/// optional features (what seeded files carry). A refusal is named as a
/// stop, never as a reason to fall back.
pub fn fallback_order() -> String {
    fallback_order_for(&reference::no_features)
}

/// [`fallback_order`] for these features.
pub fn fallback_order_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut chain: Vec<&str> = Transport::ALL.iter().map(|t| t.label()).collect();
    chain.push(OFFLINE_STEP);
    let mut out = format!(
        "**Fallback order:** {}. Take a step only when every earlier one is unavailable (not reachable, not installed or not configured, or the call failed with `{}`) or forbidden for this project or environment; skip a forbidden step entirely.\n",
        chain.join(" → "),
        FALLBACK_TRIGGER.as_str()
    );
    out.push_str(CONFIGURED_TRANSPORTS);
    out.push('\n');
    for (n, transport) in Transport::ALL.iter().enumerate() {
        let call = match reference::invocation(FALLBACK_EXAMPLE, *transport) {
            Some(call) => format!("`{call}`"),
            None => format!("(`{FALLBACK_EXAMPLE}` is not available here)"),
        };
        let extra = match transport {
            Transport::Rest => {
                " Needs a configured remote ax host; without one, REST is `unavailable`."
            }
            _ => "",
        };
        out.push_str(&format!(
            "{}. {} ({}).{extra} Discover: {}. Call, for example: {call}.\n",
            n + 1,
            transport.label(),
            condition(n),
            discovery_hint_for(*transport, feature_enabled),
        ));
    }
    out.push_str(&format!(
        "{}. {OFFLINE_STEP} (only when no transport works: {} are all unavailable or forbidden): write offline events as `{OFFLINE_PROTOCOL_PATH}` describes; a pending event is not committed until ax imports it.\n",
        Transport::ALL.len() + 1,
        listing(&Transport::ALL.map(|t| t.label())),
    ));
    out.push_str(&format!(
        "A refusal is not a fallback trigger: {} (a policy, permission or credential denial) is BLOCKED. Report it and stop that operation; never retry it over another transport or through the offline spool. After `{}`, check whether the call took effect before any retry.\n",
        codes(&REFUSALS),
        ErrorCode::TimeoutUncertain.as_str()
    ));
    out.push_str(&denials_today(feature_enabled));
    out.push_str(&format!(
        "The full reference of every transport, for the ax you run: `{} --transport all` (CLI); the ax MCP server sends the compact version with its instructions.\n",
        reference::cli::REFERENCE_COMMAND
    ));
    out
}

/// The ax repository's development governance (AX-SPEC-INTELLIGENCE-001,
/// `.agents/rules/development-orchestration.mdc`). [`Audience::Internal`]:
/// never rendered for a customer project.
pub const AX_REPOSITORY_GOVERNANCE: &str = "**AX repository governance (internal):**
- Work runs in development phases and bounded rounds under the master specification in `specs/AX-SPEC-*/`; every round has a recorded start, end and owner.
- During a round: read code, diff and run static checks only. Builds and formal tests run only at a phase boundary, on a frozen candidate commit, after the owner's yes.
- Every round ends with a rebase checkpoint onto the integration base; record the method and the pre and post commits.
- Pink Gate is PAUSED: no scoring, no threshold, no automatic activation and no automatic corrective rounds. Only the owner activates it.
- Persist evidence for every claim (round records, audit log, evidence ledger), failures as well as successes.
- Only VERIFIED is acceptance. An implementer's own review never makes a step VERIFIED.
";

/// One managed section.
#[derive(Debug, Clone, Copy)]
pub struct Section {
    pub id: &'static str,
    pub audience: Audience,
    pub render: fn(Transport) -> String,
}

fn render_fallback(_: Transport) -> String {
    fallback_order()
}

fn render_continuity(transport: Transport) -> String {
    workflow::render(&workflow::CONTINUITY, transport)
}

fn render_evidence(transport: Transport) -> String {
    workflow::render(&workflow::EVIDENCE, transport)
}

fn render_governance(_: Transport) -> String {
    AX_REPOSITORY_GOVERNANCE.to_string()
}

/// Every managed section, in the order they are rendered.
pub static SECTIONS: &[Section] = &[
    Section {
        id: "fallback",
        audience: Audience::Customer,
        render: render_fallback,
    },
    Section {
        id: "continuity",
        audience: Audience::Customer,
        render: render_continuity,
    },
    Section {
        id: "evidence",
        audience: Audience::Customer,
        render: render_evidence,
    },
    Section {
        id: "ax_repository_governance",
        audience: Audience::Internal,
        render: render_governance,
    },
];

/// The rules part of the Learned Memory section (P05 decision 4, ADR-004):
/// the heading and the advisory-hypothesis rules, the same on every
/// surface. Seeded only into a project where the learned memory provider is
/// enabled ([`learned_memory_enabled`]); every other project gets no Learned
/// Memory text at all.
///
/// Since P12 (plan decision 9) the operations that follow these rules are
/// generated from the registry, not written here: the action table
/// `ax_capability::actions::LEARNED_MEMORY_ACTIONS` (remote grant, CLI
/// command, transport exception per action) and
/// `ax_capability::DEFERRED_OPERATIONS`. [`learned_memory_text`] renders a
/// whole part; [`LearnedMemoryText::section`] and
/// [`LearnedMemoryText::cli_section`] seed it. This constant is the prefix
/// of every rendered variant, so other crates find the section by it.
pub const LEARNED_MEMORY_SECTION: &str = "**Learned Memory:** This project enables the learned memory provider (`memoryProviders.providers.learned`). A result it returns is an advisory hypothesis, never authoritative: check it against the code graph, the approved spec or a stored memory before you act on it, never record it as a decision, fix or fact on its own, and when it disagrees with an authoritative source, the authoritative source wins.";

/// The rules part of the Learned Memory section for CLI-only surfaces: the
/// same rules as [`LEARNED_MEMORY_SECTION`]. The generated CLI-only
/// operations that follow name only `ax learned-memory` commands: no MCP
/// tool, action or route (P06-C01-A-F10).
pub const LEARNED_MEMORY_CLI_SECTION: &str = LEARNED_MEMORY_SECTION;

/// The opening of the training part of the Learned Memory section (P08-R04,
/// P08-SV-F05): appended, with the generated training operations, only
/// where training is enabled ([`training_enabled`]); a project where it is
/// off gets no training text at all. Every rendered training part starts
/// with it.
pub const LEARNED_MEMORY_TRAINING_SECTION: &str = "Training is enabled on this machine (`learnedMemory.training`, off by default): it runs the external trainer configured on the machine, and a trained adapter is a draft that nothing activates.";

/// The opening of the training part for CLI-only surfaces: the same as
/// [`LEARNED_MEMORY_TRAINING_SECTION`].
pub const LEARNED_MEMORY_TRAINING_CLI_SECTION: &str = LEARNED_MEMORY_TRAINING_SECTION;

/// The tool whose actions the Learned Memory section renders.
pub const LEARNED_MEMORY_TOOL: &str = "ax_learned_memory";

/// The actions only the training part names (P08-SV-F05). Each is an
/// action of `LEARNED_MEMORY_ACTIONS` (tested); the others belong to the
/// base part.
pub const TRAINING_ACTIONS: [&str; 6] = [
    "hardware",
    "train",
    "train_status",
    "train_cancel",
    "evaluate",
    "feasibility",
];

/// The actions that work while the provider is off (the MCP schema of
/// `ax_learned_memory`: "while off only status and hardware work").
const WORKS_WHILE_OFF: [&str; 2] = ["status", "hardware"];

/// The arguments the seeded CLI example of an action carries, where the
/// command needs one or the safe form is the example (a dry run). The
/// registry holds the command words (`ActionSpec::cli`); the arguments are
/// the clap tree's, checked by `ax-cli`'s `instructions_cli_tests` through
/// the CLI reference, which renders the same commands
/// ([`learned_memory_cli_command`]).
const CLI_EXAMPLE_ARGS: [(&str, &str); 12] = [
    ("consolidate", "--dry-run"),
    ("show", "<id>"),
    ("conflicts", "--state open"),
    ("resolve", "<id> --resolution <text>"),
    ("dataset_show", "<dataset_version>"),
    ("dataset_validate", "<dataset_version>"),
    ("dataset_build", "--dry-run"),
    ("train", "--dry-run"),
    ("train_cancel", "<job_id>"),
    ("evaluate", "--dataset <dataset_version>"),
    ("affected", "<source-id>"),
    ("sweep", "--dry-run"),
];

/// The actions whose MCP call takes `dryRun` to report without writing
/// (the MCP schema of `ax_learned_memory`; `train` from P12-R03 on, `sweep`
/// from P14 on).
const MCP_DRY_RUN: [&str; 4] = ["consolidate", "dataset_build", "train", "sweep"];

/// What an action does beyond reading or writing, where an agent needs to
/// know it. Transport-neutral: no action, tool or route is named here.
const ACTION_NOTES: [(&str, &str); 6] = [
    ("resolve", "records a decision a person made"),
    (
        "train",
        "starts one job in the background; the adapter it produces is a draft that nothing activates",
    ),
    (
        "evaluate",
        "scores a dataset with the retrieval baseline and records the feasibility gate, which stays `not_measured` until a learned model is measured",
    ),
    (
        "hardware",
        "reports this machine and why training would be off",
    ),
    (
        "affected",
        "lists the ids of what was derived from one source, never its text",
    ),
    (
        "sweep",
        "invalidates what depends on deleted or revoked sources, revokes those datasets and their draft adapters, and purges past retention; no model exists yet, so none is retrained",
    ),
];

/// The two parts of the Learned Memory section (P08-SV-F05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LearnedPart {
    /// Seeded wherever learned memory is on.
    Base,
    /// Seeded only where training is enabled as well.
    Training,
}

/// The non-deferred actions of `ax_learned_memory` that `part` names, in
/// the order of the action table.
pub fn learned_memory_actions(part: LearnedPart) -> Vec<&'static ActionSpec> {
    LEARNED_MEMORY_ACTIONS
        .iter()
        .filter(|a| !ax_capability::is_deferred_learned_memory_action(a.name))
        .filter(|a| TRAINING_ACTIONS.contains(&a.name) == (part == LearnedPart::Training))
        .collect()
}

/// The seeded CLI example of an action: `ax <words>` from the action table
/// and its example arguments. `None` for an action without a CLI command.
pub fn learned_memory_cli_command(action: &ActionSpec) -> Option<String> {
    let words = action.cli?;
    Some(
        match CLI_EXAMPLE_ARGS
            .iter()
            .find(|(name, _)| *name == action.name)
        {
            Some((_, args)) => format!("ax {words} {args}"),
            None => format!("ax {words}"),
        },
    )
}

fn ticked(text: &str) -> String {
    format!("`{text}`")
}

/// `A`, `A and B`, `A, B and C` of owned strings.
fn listing_of(items: &[String]) -> String {
    let refs: Vec<&str> = items.iter().map(String::as_str).collect();
    listing(&refs)
}

/// Who may call an action remotely, as a phrase.
fn grant_label(grant: RemoteGrant) -> &'static str {
    match grant {
        RemoteGrant::Read => "any project grant",
        RemoteGrant::Write => "the write grant",
        RemoteGrant::Admin => "the admin grant",
        RemoteGrant::NotRemote => "no remote call (not served remotely)",
    }
}

/// The remote grant each action needs, grouped by grant in the order the
/// grants first occur: "any project grant for `a` and `b`; the admin grant
/// for `c`". From the action table.
pub(crate) fn action_grants(actions: &[&ActionSpec]) -> String {
    let mut groups: Vec<(RemoteGrant, Vec<String>)> = Vec::new();
    for action in actions {
        let name = ticked(action.name);
        match groups.iter_mut().find(|(g, _)| *g == action.remote) {
            Some((_, list)) => list.push(name),
            None => groups.push((action.remote, vec![name])),
        }
    }
    groups
        .iter()
        .map(|(grant, names)| format!("{} for {}", grant_label(*grant), listing_of(names)))
        .collect::<Vec<_>>()
        .join("; ")
}

/// One run of deferred operations with the same step and reason.
pub(crate) type DeferredGroup = (&'static str, &'static str, Vec<&'static DeferredOperation>);

/// The deferred operations of `capability`, in table order, one group per
/// run of operations with the same step and reason.
pub(crate) fn deferred_groups(capability: &str) -> Vec<DeferredGroup> {
    let mut groups: Vec<DeferredGroup> = Vec::new();
    for op in DEFERRED_OPERATIONS
        .iter()
        .filter(|d| d.capability == capability)
    {
        match groups.last_mut() {
            Some((step, reason, ops)) if *step == op.step && *reason == op.reason => ops.push(op),
            _ => groups.push((op.step, op.reason, vec![op])),
        }
    }
    groups
}

/// The operations of `capability` that are not built, for `transport`: by
/// action name (MCP and REST) or by the proposed command words (CLI; not in
/// backticks, because no such command exists). The deferred ones in groups
/// with their step and reason, then the unsupported ones (P12-SV-F02) with
/// their reason.
pub(crate) fn deferred_text(capability: &str, transport: Transport) -> String {
    let name = |action: &str, proposed_cli: &str| match transport {
        Transport::Cli => format!("ax {proposed_cli}"),
        Transport::Mcp | Transport::Rest => ticked(action),
    };
    deferred_groups(capability)
        .iter()
        .map(|(step, reason, ops)| {
            let names: Vec<String> = ops
                .iter()
                .map(|op| name(op.action, op.proposed_cli))
                .collect();
            format!("{} (deferred to {step}: {reason})", listing_of(&names))
        })
        .chain(
            UNSUPPORTED_OPERATIONS
                .iter()
                .filter(|u| u.capability == capability)
                .map(|u| {
                    format!(
                        "{} (unsupported, not planned: {})",
                        name(u.action, u.proposed_cli),
                        u.reason
                    )
                }),
        )
        .collect::<Vec<_>>()
        .join("; ")
}

/// One part of the Learned Memory operations for MCP-mode surfaces: the
/// MCP actions with their remote grants, what writes, dry runs, notes and
/// transport exceptions, the CLI commands, and (base part) the REST route
/// and the deferred operations.
fn mcp_operations(part: LearnedPart) -> String {
    let actions = learned_memory_actions(part);
    let mut out: Vec<String> = Vec::new();
    let names: Vec<String> = actions.iter().map(|a| ticked(a.name)).collect();
    out.push(match part {
        LearnedPart::Base => format!(
            "Operations: the MCP tool `{LEARNED_MEMORY_TOOL}`, actions {}.",
            listing_of(&names)
        ),
        LearnedPart::Training => format!("Training actions: {}.", listing_of(&names)),
    });
    out.push(format!("Remote grant: {}.", action_grants(&actions)));
    let writers: Vec<String> = actions
        .iter()
        .filter(|a| a.writes_state())
        .map(|a| ticked(a.name))
        .collect();
    if !writers.is_empty() {
        out.push(format!(
            "{} write; the others only read.",
            listing_of(&writers)
        ));
    }
    let dry: Vec<String> = actions
        .iter()
        .filter(|a| MCP_DRY_RUN.contains(&a.name))
        .map(|a| ticked(a.name))
        .collect();
    if !dry.is_empty() {
        out.push(format!(
            "Pass `dryRun: true` to {} to preview without writing.",
            listing_of(&dry)
        ));
    }
    for action in &actions {
        if let Some((_, note)) = ACTION_NOTES.iter().find(|(n, _)| *n == action.name) {
            out.push(format!("`{}` {note}.", action.name));
        }
    }
    for action in &actions {
        if let Some(exception) = action.exception {
            out.push(format!("`{}`: {exception}.", action.name));
        }
    }
    let commands: Vec<String> = actions
        .iter()
        .filter_map(|a| learned_memory_cli_command(a))
        .map(|c| ticked(&c))
        .collect();
    out.push(format!(
        "On the CLI, each with `--json`: {}.",
        listing_of(&commands)
    ));
    match part {
        LearnedPart::Base => {
            if let Some(route) =
                ax_capability::get(LEARNED_MEMORY_TOOL).and_then(ax_capability::rest_route)
            {
                out.push(format!(
                    "Over REST, on a configured remote ax host, call the same actions with the same grants through `POST {route}` (`GET` for an action that only reads)."
                ));
            }
            out.push(
                "Datasets never leave the machine. Their results are advisory as well, never authoritative."
                    .to_string(),
            );
            let off: Vec<String> = actions
                .iter()
                .filter(|a| WORKS_WHILE_OFF.contains(&a.name))
                .map(|a| ticked(a.name))
                .collect();
            out.push(format!(
                "While the provider is off, of these only {} works.",
                listing_of(&off)
            ));
            let deferred = deferred_text(LEARNED_MEMORY_TOOL, Transport::Mcp);
            if !deferred.is_empty() {
                out.push(format!(
                    "Not built, so a call answers `{}`: {deferred}.",
                    DEFERRED_ERROR.as_str()
                ));
            }
        }
        LearnedPart::Training => {
            for action in actions.iter().filter(|a| WORKS_WHILE_OFF.contains(&a.name)) {
                out.push(format!(
                    "`{}` works while the provider is off as well.",
                    action.name
                ));
            }
        }
    }
    out.join(" ")
}

/// One part of the Learned Memory operations for CLI-only surfaces: the
/// `ax learned-memory` commands only, with what reads and what writes,
/// notes and (base part) the deferred operations. No MCP tool, action or
/// route.
fn cli_operations(part: LearnedPart) -> String {
    let actions = learned_memory_actions(part);
    let command = |a: &ActionSpec| learned_memory_cli_command(a).map(|c| ticked(&c));
    let mut out: Vec<String> = Vec::new();
    let reads: Vec<String> = actions
        .iter()
        .filter(|a| !a.writes_state())
        .filter_map(|a| command(a))
        .collect();
    let writes: Vec<String> = actions
        .iter()
        .filter(|a| a.writes_state())
        .filter_map(|a| command(a))
        .collect();
    let label = match part {
        LearnedPart::Base => "Operations",
        LearnedPart::Training => "Training operations",
    };
    let mut sentence = format!("{label}, each with `--json`:");
    if !reads.is_empty() {
        sentence.push_str(&format!(" {} read", listing_of(&reads)));
    }
    if !writes.is_empty() {
        if !reads.is_empty() {
            sentence.push(';');
        }
        sentence.push_str(&format!(" {} write", listing_of(&writes)));
    }
    sentence.push('.');
    out.push(sentence);
    if actions.iter().any(|a| {
        a.writes_state() && learned_memory_cli_command(a).is_some_and(|c| c.contains("--dry-run"))
    }) {
        out.push(
            "A command shown with `--dry-run` only reports; without `--dry-run` it writes."
                .to_string(),
        );
    }
    for action in &actions {
        let Some((_, note)) = ACTION_NOTES.iter().find(|(n, _)| *n == action.name) else {
            continue;
        };
        if let Some(cmd) = command(action) {
            out.push(format!("{cmd} {note}."));
        }
    }
    let off: Vec<String> = actions
        .iter()
        .filter(|a| WORKS_WHILE_OFF.contains(&a.name))
        .filter_map(|a| a.cli.map(|words| ticked(&format!("ax {words}"))))
        .collect();
    match part {
        LearnedPart::Base => {
            out.push(
                "Datasets never leave the machine. Their results are advisory as well, never authoritative."
                    .to_string(),
            );
            out.push(format!(
                "While the provider is off, of these only {} works.",
                listing_of(&off)
            ));
            let deferred = deferred_text(LEARNED_MEMORY_TOOL, Transport::Cli);
            if !deferred.is_empty() {
                out.push(format!(
                    "Not built yet, so no such command exists and ax answers `{}`: {deferred}.",
                    DEFERRED_ERROR.as_str()
                ));
            }
        }
        LearnedPart::Training => {
            for cmd in off {
                out.push(format!("{cmd} works while the provider is off as well."));
            }
        }
    }
    out.join(" ")
}

/// The whole Learned Memory text of `part` for `transport`: the rules (or
/// the training opening) and the generated operations. MCP gives the text
/// for MCP-mode surfaces, CLI the CLI-only text; REST has no seeded surface
/// of its own and gets the MCP-mode text.
pub fn learned_memory_text(part: LearnedPart, transport: Transport) -> String {
    let opening = match part {
        LearnedPart::Base => LEARNED_MEMORY_SECTION,
        LearnedPart::Training => LEARNED_MEMORY_TRAINING_SECTION,
    };
    let operations = match transport {
        Transport::Cli => cli_operations(part),
        Transport::Mcp | Transport::Rest => mcp_operations(part),
    };
    format!("{opening} {operations}")
}

/// The heading that marks [`LEARNED_MEMORY_SECTION`] and
/// [`LEARNED_MEMORY_CLI_SECTION`] in a seeded text.
pub const LEARNED_MEMORY_HEADING: &str = "**Learned Memory:**";

thread_local! {
    /// The machine configuration the tests let [`learned_memory_enabled`]
    /// read instead of `~/.ax/config.json` (`Some(None)`: no machine file).
    static TEST_MACHINE_CONFIG: std::cell::RefCell<Option<Option<std::path::PathBuf>>> =
        const { std::cell::RefCell::new(None) };
}

/// Read the machine configuration from `path` (`None`: no machine file) in
/// this thread instead of `~/.ax/config.json`; `None` restores the real
/// file. For tests, in this crate and in the crates that assert seeded text
/// (P05-R06-F14), so the developer's own Learned Memory setting never
/// changes what they see. Only the calling thread is affected.
#[doc(hidden)]
pub fn set_test_machine_config(path: Option<Option<std::path::PathBuf>>) {
    TEST_MACHINE_CONFIG.with(|c| *c.borrow_mut() = path);
}

/// The machine configuration file (`~/.ax/config.json`).
fn machine_config_path() -> Option<std::path::PathBuf> {
    if let Some(path) = TEST_MACHINE_CONFIG.with(|c| c.borrow().clone()) {
        return path;
    }
    ax_utils::paths::home_dir().map(|home| home.join(".ax").join("config.json"))
}

/// Whether the learned memory provider is enabled for the project at
/// `project_root`: the `memoryProviders` layer and its `learned` switch,
/// resolved by `ax_memory::provider::load_config` (the machine decides, the
/// project may only restrict; a broken file fails closed, off).
pub fn learned_memory_enabled(project_root: &std::path::Path) -> bool {
    learned_memory_enabled_with(machine_config_path().as_deref(), project_root)
}

/// [`learned_memory_enabled`] with the machine configuration at `machine`.
pub fn learned_memory_enabled_with(
    machine: Option<&std::path::Path>,
    project_root: &std::path::Path,
) -> bool {
    ax_memory::provider::load_config(machine, project_root)
        .config
        .kind_enabled(ax_memory::provider::ProviderKind::Learned)
}

/// The Learned Memory section for MCP-mode surfaces when `enabled`, else
/// nothing. Without the training part: [`LearnedMemoryText::section`] adds
/// it where training is enabled.
pub fn learned_memory_section(enabled: bool) -> Option<String> {
    enabled.then(|| learned_memory_text(LearnedPart::Base, Transport::Mcp))
}

/// The Learned Memory section for CLI-only surfaces when `enabled`, else
/// nothing. Without the training part: [`LearnedMemoryText::cli_section`]
/// adds it where training is enabled.
pub fn learned_memory_cli_section(enabled: bool) -> Option<String> {
    enabled.then(|| learned_memory_text(LearnedPart::Base, Transport::Cli))
}

// The training keys, mirrored from `ax_training::config` (the source of
// truth: `LEARNED_MEMORY_KEY`, `TRAINING_KEY`, `MAX_TRAINER_ARGS`,
// `MAX_TRAINER_ARG_BYTES`, `apply_machine`, `apply_project`,
// `parse_trainer`, `load_training_config` and `training_gate`). ax-policy
// reads the JSON itself rather than depend on ax-training, which would pull
// the job store and the knowledge crate into every crate that seeds
// instructions. Keep the two in step.

/// The top-level key (`ax_training::config::LEARNED_MEMORY_KEY`).
const TRAINING_PARENT_KEY: &str = "learnedMemory";
/// The key under it (`ax_training::config::TRAINING_KEY`).
const TRAINING_KEY: &str = "training";
/// Most argv entries of the trainer command
/// (`ax_training::config::MAX_TRAINER_ARGS`).
const MAX_TRAINER_ARGS: usize = 64;
/// Longest argv entry in bytes (`ax_training::config::MAX_TRAINER_ARG_BYTES`).
const MAX_TRAINER_ARG_BYTES: usize = 4096;

/// A config document at `path`: `Ok(None)` when the file is missing,
/// `Err(())` when it cannot be read or is not a JSON object (training
/// fails closed on either, as `ax_training::config::load_training_config`).
fn read_config_object(path: &std::path::Path) -> Result<Option<serde_json::Value>, ()> {
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(value) if value.is_object() => Ok(Some(value)),
            _ => Err(()),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

/// `learnedMemory.training` of a config document, when it is an object
/// (anything else is ignored, as in `ax_training::config`).
fn training_object(
    document: &serde_json::Value,
) -> Option<&serde_json::Map<String, serde_json::Value>> {
    document
        .get(TRAINING_PARENT_KEY)?
        .get(TRAINING_KEY)?
        .as_object()
}

/// Whether `trainer` is a usable trainer: an object whose `command` holds 1
/// to [`MAX_TRAINER_ARGS`] non-empty strings of at most
/// [`MAX_TRAINER_ARG_BYTES`] bytes without NUL, and whose `workingDir`, if
/// any, is an absolute path (`ax_training::config::parse_trainer`).
fn trainer_configured(trainer: &serde_json::Value) -> bool {
    let Some(object) = trainer.as_object() else {
        return false;
    };
    let command = object
        .get("command")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|items| {
            (1..=MAX_TRAINER_ARGS).contains(&items.len())
                && items.iter().all(|item| {
                    item.as_str().is_some_and(|text| {
                        !text.is_empty()
                            && text.len() <= MAX_TRAINER_ARG_BYTES
                            && !text.contains('\0')
                    })
                })
        });
    let working_dir = match object.get("workingDir") {
        None | Some(serde_json::Value::Null) => true,
        Some(serde_json::Value::String(text)) => std::path::Path::new(text).is_absolute(),
        Some(_) => false,
    };
    command && working_dir
}

/// Whether training is enabled for the project at `project_root`, as the
/// training gate decides it (`ax_training::config::training_gate`): learned
/// memory is enabled ([`learned_memory_enabled`]), the machine config sets
/// `learnedMemory.training.enabled: true` and a usable
/// `learnedMemory.training.trainer.command`, and the project's `ax.json`
/// does not set `learnedMemory.training.enabled: false`. Off by default; a
/// broken file fails closed.
pub fn training_enabled(project_root: &std::path::Path) -> bool {
    training_enabled_with(machine_config_path().as_deref(), project_root)
}

/// [`training_enabled`] with the machine configuration at `machine`.
pub fn training_enabled_with(
    machine: Option<&std::path::Path>,
    project_root: &std::path::Path,
) -> bool {
    if !learned_memory_enabled_with(machine, project_root) {
        return false;
    }
    // The machine decides: training on and a trainer configured.
    let Some(Ok(Some(machine))) = machine.map(read_config_object) else {
        return false;
    };
    let Some(training) = training_object(&machine) else {
        return false;
    };
    if training.get("enabled") != Some(&serde_json::Value::Bool(true)) {
        return false;
    }
    if !training.get("trainer").is_some_and(trainer_configured) {
        return false;
    }
    // The project may only switch it off; an unusable value or file
    // restricts.
    match read_config_object(&project_root.join("ax.json")) {
        Err(()) => false,
        Ok(None) => true,
        Ok(Some(project)) => matches!(
            training_object(&project).and_then(|t| t.get("enabled")),
            None | Some(serde_json::Value::Bool(true))
        ),
    }
}

/// Which Learned Memory text a project receives: none, the section without
/// training, or the section with its training text (P08-SV-F05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LearnedMemoryText {
    /// Learned memory is off: no Learned Memory text.
    #[default]
    Off,
    /// Learned memory is on, training is off: the section without training.
    On,
    /// Learned memory and training are on: the section with training.
    WithTraining,
}

impl LearnedMemoryText {
    /// The text for these switches; training without learned memory is off.
    pub fn new(learned: bool, training: bool) -> Self {
        match (learned, training) {
            (false, _) => Self::Off,
            (true, false) => Self::On,
            (true, true) => Self::WithTraining,
        }
    }

    /// The text for the project at `project_root`
    /// ([`learned_memory_enabled`] and [`training_enabled`]).
    pub fn for_project(project_root: &std::path::Path) -> Self {
        Self::for_project_with(machine_config_path().as_deref(), project_root)
    }

    /// [`LearnedMemoryText::for_project`] with the machine configuration at
    /// `machine`.
    pub fn for_project_with(
        machine: Option<&std::path::Path>,
        project_root: &std::path::Path,
    ) -> Self {
        Self::new(
            learned_memory_enabled_with(machine, project_root),
            training_enabled_with(machine, project_root),
        )
    }

    /// Whether any Learned Memory text is seeded.
    pub fn is_on(self) -> bool {
        self != Self::Off
    }

    /// The section for MCP-mode surfaces, generated
    /// ([`learned_memory_text`]): the base part, with the training part only
    /// when training is on.
    pub fn section(self) -> Option<String> {
        self.compose(Transport::Mcp)
    }

    /// The section for CLI-only surfaces, generated
    /// ([`learned_memory_text`]): the base part, with the training part only
    /// when training is on. It names no MCP tool, action or route.
    pub fn cli_section(self) -> Option<String> {
        self.compose(Transport::Cli)
    }

    fn compose(self, transport: Transport) -> Option<String> {
        let base = || learned_memory_text(LearnedPart::Base, transport);
        match self {
            Self::Off => None,
            Self::On => Some(base()),
            Self::WithTraining => Some(format!(
                "{} {}",
                base(),
                learned_memory_text(LearnedPart::Training, transport)
            )),
        }
    }
}

impl From<bool> for LearnedMemoryText {
    /// Learned memory on or off, training off.
    fn from(learned: bool) -> Self {
        Self::new(learned, false)
    }
}

/// The sections `audiences` receives, for `transport`, separated by blank
/// lines. Internal sections are left out unless the project opted in.
pub fn managed_sections(transport: Transport, audiences: Audiences) -> String {
    SECTIONS
        .iter()
        .filter(|s| audiences.includes(s.audience))
        .map(|s| (s.render)(transport).trim_end().to_string())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(text: &str, needle: &str) -> usize {
        text.find(needle)
            .unwrap_or_else(|| panic!("missing {needle}: {text}"))
    }

    #[test]
    fn the_fallback_order_is_mcp_cli_rest_offline() {
        let text = fallback_order();
        assert!(text.contains("MCP → CLI → REST → Offline spool"), "{text}");
        let steps: Vec<usize> = ["\n1. MCP", "\n2. CLI", "\n3. REST", "\n4. Offline spool"]
            .iter()
            .map(|s| position(&text, s))
            .collect();
        assert!(steps.windows(2).all(|w| w[0] < w[1]), "{text}");
    }

    #[test]
    fn a_configured_restriction_wins_over_the_default_order() {
        // OD-15: the order shown is only the default; a forbidden transport
        // is never used, and the agent is told where ax names them.
        let text = fallback_order();
        let rule = text
            .lines()
            .find(|l| l.starts_with("This is the default order."))
            .expect("the configured-transports rule");
        for needle in [
            "`ax.json`",
            "`~/.ax/config.json`",
            "never use a forbidden transport, not even the offline spool",
            "Preflight and `ax status`",
        ] {
            assert!(rule.contains(needle), "{needle}: {rule}");
        }
        // It comes right after the order and before the first step.
        assert!(position(&text, "This is the default order.") < position(&text, "\n1. MCP"));
    }

    #[test]
    fn each_later_step_needs_every_earlier_one_to_be_out() {
        let text = fallback_order();
        let line = |prefix: &str| {
            text.lines()
                .find(|l| l.starts_with(prefix))
                .unwrap_or_else(|| panic!("{prefix}"))
                .to_string()
        };
        assert!(line("1. MCP").contains("first choice"));
        assert!(line("2. CLI").contains("only when MCP is unavailable or forbidden"));
        assert!(line("3. REST").contains("only when MCP and CLI are unavailable or forbidden"));
        assert!(line("3. REST").contains("REST is `unavailable`"));
        assert!(line("4. Offline spool").contains("only when no transport works"));
        assert!(line("4. Offline spool").contains(OFFLINE_PROTOCOL_PATH));
    }

    #[test]
    fn a_refusal_is_never_a_fallback_trigger() {
        let text = fallback_order();
        let rule = text
            .lines()
            .find(|l| l.starts_with("A refusal is not a fallback trigger"))
            .expect("refusal rule");
        for code in REFUSALS {
            assert!(rule.contains(&format!("`{}`", code.as_str())), "{rule}");
        }
        assert!(rule.contains("BLOCKED"));
        assert!(rule.contains("never retry it over another transport"));
        assert!(!rule.contains(&format!("`{}`", FALLBACK_TRIGGER.as_str())));
        assert!(!REFUSALS.contains(&FALLBACK_TRIGGER));
        // The refusal rule comes after every step, so no step reads as an
        // exception to it.
        assert!(position(&text, "A refusal") > position(&text, "4. Offline spool"));
    }

    #[test]
    fn todays_denial_shapes_are_listed_as_blocked() {
        // P03-R05-F07: not every refusal carries a taxonomy code yet (P04-R02
        // codes only the causes it knows), so the rule also names the
        // refusals an agent really sees.
        let off = fallback_order();
        let on = fallback_order_for(&|_| true);
        for text in [&off, &on] {
            let line = text
                .lines()
                .find(|l| l.starts_with(DENIALS_LABEL))
                .expect("denials line");
            assert!(line.contains("BLOCKED"), "{line}");
            assert!(line.contains("`ax_guard`") && line.contains("`\"allowed\": false`"));
            assert!(line.contains("`ax policy guard <path>`"));
            for (status, message) in HTTP_DENIALS {
                assert!(line.contains(&format!("{status} `{message}`")), "{message}");
            }
            assert!(line.contains(WRITE_GRANT_DENIAL));
            assert!(position(text, DENIALS_LABEL) > position(text, "A refusal is not"));
        }
        let off_line = off.lines().find(|l| l.starts_with(DENIALS_LABEL)).unwrap();
        let on_line = on.lines().find(|l| l.starts_with(DENIALS_LABEL)).unwrap();
        for code in reference::INTELLIGENCE_DENIAL_CODES {
            assert!(on_line.contains(&format!("`{code}`")), "{code}");
        }
        assert!(!off_line.contains("ax_intelligence"), "{off_line}");
    }

    #[test]
    fn the_openapi_hint_follows_the_feature() {
        // P03-R04 observation: without the feature, the OpenAPI document of
        // the intelligence route is not named.
        assert!(!fallback_order().contains("/v1/openapi/"));
        assert!(!discovery_hint(Transport::Rest).contains("/v1/openapi/"));
        assert!(fallback_order_for(&|_| true).contains("/v1/openapi/intelligence.json"));
    }

    #[test]
    fn the_fallback_points_to_the_reference_command() {
        assert!(fallback_order().contains(&format!(
            "`{} --transport all`",
            reference::cli::REFERENCE_COMMAND
        )));
    }

    #[test]
    fn the_fallback_calls_come_from_the_transport_references() {
        let text = fallback_order();
        for transport in Transport::ALL {
            let call = reference::invocation(FALLBACK_EXAMPLE, transport)
                .expect("preflight is reachable on every transport");
            assert!(text.contains(&format!("`{call}`")), "{call}");
            let full = reference::reference(transport, &|_| true);
            for hint in discovery_hint(transport).split('`').skip(1).step_by(2) {
                let hint = hint.trim_start_matches("GET ").trim_start_matches("POST ");
                assert!(full.contains(hint), "{hint} is not in the reference");
            }
        }
    }

    #[test]
    fn internal_governance_is_absent_for_customers() {
        let customer = managed_sections(Transport::Mcp, Audiences::CUSTOMER);
        let default = managed_sections(Transport::Mcp, Audiences::default());
        assert_eq!(customer, default);
        for text in [customer, default] {
            for needle in [
                "Pink Gate",
                "rebase checkpoint",
                "phase boundary",
                "AX repository governance",
                "VERIFIED",
            ] {
                assert!(!text.contains(needle), "{needle}");
            }
            assert!(text.contains("**Fallback order:**"));
            assert!(text.contains(&format!("**{}**", workflow::CONTINUITY.title)));
            assert!(text.contains(&format!("**{}**", workflow::EVIDENCE.title)));
        }
    }

    #[test]
    fn internal_governance_is_present_when_opted_in() {
        let text = managed_sections(Transport::Mcp, Audiences::WITH_INTERNAL);
        for needle in [
            "Pink Gate is PAUSED",
            "no scoring",
            "no automatic activation",
            "rebase checkpoint",
            "phase boundary",
            "Only VERIFIED is acceptance",
            "Persist evidence",
        ] {
            assert!(text.contains(needle), "{needle}");
        }
        assert!(text.starts_with(&managed_sections(Transport::Mcp, Audiences::CUSTOMER)));
    }

    #[test]
    fn only_the_governance_section_is_internal() {
        let internal: Vec<&str> = SECTIONS
            .iter()
            .filter(|s| s.audience == Audience::Internal)
            .map(|s| s.id)
            .collect();
        assert_eq!(internal, ["ax_repository_governance"]);
    }

    /// Text only the training part of the Learned Memory section carries
    /// (P08-R04, P08-SV-F05).
    const TRAINING_NEEDLES: [&str; 8] = [
        "Training is enabled on this machine",
        "`learnedMemory.training`",
        "external trainer configured on the machine",
        "`ax learned-memory hardware`",
        "`ax learned-memory train --dry-run`",
        "`ax learned-memory train status`",
        "`ax learned-memory evaluate --dataset <dataset_version>`",
        "`not_measured`",
    ];

    const LEARNED_ON: &str =
        r#"{"memoryProviders": {"enabled": true, "providers": {"learned": true}}}"#;

    const TRAINING_ON: &str = r#"{"memoryProviders": {"enabled": true, "providers": {"learned": true}}, "learnedMemory": {"training": {"enabled": true, "trainer": {"command": ["/opt/trainer/bin/train"]}}}}"#;

    /// P08-SV-F05 (plan P08 R04): the seeded text mentions training only if
    /// training is enabled: learned memory on, the machine sets
    /// `learnedMemory.training.enabled: true` and a trainer, and the project
    /// does not switch it off.
    #[test]
    fn training_text_follows_the_training_gate() {
        let machine = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let config = machine.path().join("config.json");
        let text = |machine: Option<&std::path::Path>| {
            LearnedMemoryText::for_project_with(machine, project.path())
        };

        // Off by default: no file, or learned memory alone.
        assert!(!training_enabled_with(None, project.path()));
        assert_eq!(text(None), LearnedMemoryText::Off);
        assert_eq!(text(None).section(), None);
        assert_eq!(text(None).cli_section(), None);
        std::fs::write(&config, LEARNED_ON).unwrap();
        assert!(!training_enabled_with(Some(&config), project.path()));
        assert_eq!(text(Some(config.as_path())), LearnedMemoryText::On);
        let on = text(Some(config.as_path())).section().unwrap();
        assert_eq!(on, learned_memory_text(LearnedPart::Base, Transport::Mcp));
        assert!(on.starts_with(LEARNED_MEMORY_SECTION), "{on}");
        let on_cli = text(Some(config.as_path())).cli_section().unwrap();
        assert_eq!(
            on_cli,
            learned_memory_text(LearnedPart::Base, Transport::Cli)
        );
        assert!(on_cli.starts_with(LEARNED_MEMORY_CLI_SECTION), "{on_cli}");
        assert!(!on.contains(LEARNED_MEMORY_TRAINING_SECTION));
        assert!(!on_cli.contains(LEARNED_MEMORY_TRAINING_CLI_SECTION));
        for needle in TRAINING_NEEDLES {
            assert!(!on.contains(needle), "{needle}");
            assert!(!on_cli.contains(needle), "{needle}");
        }

        // Training enabled without a trainer, or with an unusable one: off.
        for training in [
            r#"{"enabled": true}"#,
            r#"{"enabled": true, "trainer": {"command": []}}"#,
            r#"{"enabled": true, "trainer": {"command": [""]}}"#,
            r#"{"enabled": true, "trainer": {"command": ["t"], "workingDir": "relative"}}"#,
            r#"{"enabled": "yes", "trainer": {"command": ["t"]}}"#,
            r#"{"enabled": false, "trainer": {"command": ["t"]}}"#,
        ] {
            std::fs::write(
                &config,
                format!(
                    r#"{{"memoryProviders": {{"enabled": true, "providers": {{"learned": true}}}}, "learnedMemory": {{"training": {training}}}}}"#
                ),
            )
            .unwrap();
            assert!(
                !training_enabled_with(Some(&config), project.path()),
                "{training}"
            );
            assert_eq!(
                text(Some(config.as_path())),
                LearnedMemoryText::On,
                "{training}"
            );
        }

        // The machine enables training and configures a trainer: on.
        std::fs::write(&config, TRAINING_ON).unwrap();
        assert!(training_enabled_with(Some(&config), project.path()));
        assert_eq!(
            text(Some(config.as_path())),
            LearnedMemoryText::WithTraining
        );
        let with = text(Some(config.as_path())).section().unwrap();
        assert!(with.starts_with(LEARNED_MEMORY_SECTION), "{with}");
        assert_eq!(with.matches(LEARNED_MEMORY_HEADING).count(), 1);
        for needle in TRAINING_NEEDLES {
            assert!(with.contains(needle), "{needle}");
        }
        for needle in [
            "`hardware`",
            "`train`",
            "`train_status`",
            "`train_cancel`",
            "`evaluate`",
            "`feasibility`",
            "`ax learned-memory train cancel <job_id>`",
            "`ax learned-memory feasibility`",
            "`hardware` works while the provider is off as well",
        ] {
            assert!(with.contains(needle), "{needle}");
        }
        for id in workflow::backticked_tool_names(&with) {
            assert!(ax_capability::get(id).is_some(), "{id}");
        }
        let with_cli = text(Some(config.as_path())).cli_section().unwrap();
        assert!(
            with_cli.starts_with(LEARNED_MEMORY_CLI_SECTION),
            "{with_cli}"
        );
        for needle in TRAINING_NEEDLES {
            assert!(with_cli.contains(needle), "{needle}");
        }
        for needle in [
            "`ax learned-memory train cancel <job_id>`",
            "`ax learned-memory feasibility`",
            "`ax learned-memory hardware` works while the provider is off as well",
        ] {
            assert!(with_cli.contains(needle), "{needle}");
        }
        // The CLI-only variant still names no MCP action, tool or route.
        for action in ["`train_status`", "`train_cancel`", "`dataset_build`"] {
            assert!(!with_cli.contains(action), "{action}");
        }
        assert!(workflow::backticked_tool_names(&with_cli).is_empty());
        assert!(!with_cli.contains("MCP"), "{with_cli}");

        // Training on the machine, learned memory off: no text at all.
        std::fs::write(
            &config,
            TRAINING_ON.replace(r#""learned": true"#, r#""learned": false"#),
        )
        .unwrap();
        assert!(!training_enabled_with(Some(&config), project.path()));
        assert_eq!(text(Some(config.as_path())), LearnedMemoryText::Off);

        // The project switches training off; learned memory stays.
        std::fs::write(&config, TRAINING_ON).unwrap();
        std::fs::write(
            project.path().join("ax.json"),
            r#"{"learnedMemory": {"training": {"enabled": false}}}"#,
        )
        .unwrap();
        assert!(!training_enabled_with(Some(&config), project.path()));
        assert_eq!(text(Some(config.as_path())), LearnedMemoryText::On);
        // An unusable project value or file restricts too.
        for project_text in [
            r#"{"learnedMemory": {"training": {"enabled": "no"}}}"#,
            "not json",
        ] {
            std::fs::write(project.path().join("ax.json"), project_text).unwrap();
            assert!(
                !training_enabled_with(Some(&config), project.path()),
                "{project_text}"
            );
        }
        // The project cannot add what the machine lacks, and `true` or other
        // keys leave the machine's choice.
        std::fs::write(
            project.path().join("ax.json"),
            r#"{"learnedMemory": {"training": {"enabled": true, "maxWallSeconds": 600}}}"#,
        )
        .unwrap();
        assert!(training_enabled_with(Some(&config), project.path()));
        std::fs::write(&config, LEARNED_ON).unwrap();
        std::fs::write(
            project.path().join("ax.json"),
            r#"{"learnedMemory": {"training": {"enabled": true, "trainer": {"command": ["t"]}}}}"#,
        )
        .unwrap();
        assert!(!training_enabled_with(Some(&config), project.path()));

        // The boolean shorthand never adds training.
        assert_eq!(LearnedMemoryText::from(true), LearnedMemoryText::On);
        assert_eq!(LearnedMemoryText::from(false), LearnedMemoryText::Off);
        assert_eq!(LearnedMemoryText::new(false, true), LearnedMemoryText::Off);
    }

    /// P05 decision 4: the machine enables learned memory, the project may
    /// only restrict it; no file, or the project alone, keeps it off.
    #[test]
    fn learned_memory_follows_the_machine_and_the_project_restricts() {
        let machine = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let config = machine.path().join("config.json");
        assert!(!learned_memory_enabled_with(None, project.path()));
        assert!(!learned_memory_enabled_with(Some(&config), project.path()));

        // The project alone cannot switch it on.
        std::fs::write(
            project.path().join("ax.json"),
            r#"{"memoryProviders": {"enabled": true, "providers": {"learned": true}}}"#,
        )
        .unwrap();
        assert!(!learned_memory_enabled_with(None, project.path()));

        std::fs::write(
            &config,
            r#"{"memoryProviders": {"enabled": true, "providers": {"learned": true}}}"#,
        )
        .unwrap();
        assert!(learned_memory_enabled_with(Some(&config), project.path()));

        // The project restricts it.
        std::fs::write(
            project.path().join("ax.json"),
            r#"{"memoryProviders": {"providers": {"learned": false}}}"#,
        )
        .unwrap();
        assert!(!learned_memory_enabled_with(Some(&config), project.path()));

        assert_eq!(learned_memory_section(false), None);
        let text = learned_memory_section(true).unwrap();
        assert!(text.starts_with(LEARNED_MEMORY_HEADING));
        assert!(text.contains("advisory hypothesis") && text.contains("never authoritative"));
        // P06-R06-F04: the operations on every transport.
        for needle in [
            "`ax_learned_memory`",
            "`ax learned-memory status`",
            "`ax learned-memory consolidate --dry-run`",
            "`ax learned-memory show <id>`",
            "`ax learned-memory conflicts --state open`",
            // P07-C01-B F06: the dataset operations, as MCP actions and
            // as CLI commands.
            "`dataset_list`",
            "`dataset_show`",
            "`dataset_validate`",
            "`dataset_build`",
            "`dryRun: true`",
            "`ax learned-memory dataset list`",
            "`ax learned-memory dataset show <dataset_version>`",
            "`ax learned-memory dataset validate <dataset_version>`",
            "`ax learned-memory dataset build --dry-run`",
            "`POST /v1/projects/{project}/tools/ax_learned_memory`",
            "advisory as well, never authoritative",
            "of these only `status` works",
        ] {
            assert!(text.contains(needle), "{needle}");
        }
        // P08-SV-F05: the section itself carries no training text.
        for needle in TRAINING_NEEDLES {
            assert!(!text.contains(needle), "{needle}");
        }
        for id in workflow::backticked_tool_names(&text) {
            assert!(ax_capability::get(id).is_some(), "{id}");
        }
        // P06-C01-A-F10: the CLI-only variant names the same commands and
        // no MCP tool or route.
        assert_eq!(learned_memory_cli_section(false), None);
        let cli = learned_memory_cli_section(true).unwrap();
        assert!(cli.starts_with(LEARNED_MEMORY_HEADING));
        assert!(cli.contains("advisory hypothesis") && cli.contains("never authoritative"));
        for needle in [
            "`ax learned-memory status`",
            "`ax learned-memory consolidate --dry-run`",
            "`ax learned-memory show <id>`",
            "`ax learned-memory conflicts --state open`",
            "`ax learned-memory conflicts resolve <id> --resolution <text>`",
            "`ax learned-memory dataset list`",
            "`ax learned-memory dataset show <dataset_version>`",
            "`ax learned-memory dataset validate <dataset_version>`",
            "`ax learned-memory dataset build --dry-run`",
            "advisory as well, never authoritative",
            "of these only `ax learned-memory status` works",
        ] {
            assert!(cli.contains(needle), "{needle}");
        }
        for needle in TRAINING_NEEDLES {
            assert!(!cli.contains(needle), "{needle}");
        }
        // The CLI-only variant names no MCP action either.
        for action in [
            "`dataset_list`",
            "`dataset_build`",
            "`dryRun",
            "`train_status`",
            "`train_cancel`",
        ] {
            assert!(!cli.contains(action), "{action}");
        }
        assert!(workflow::backticked_tool_names(&cli).is_empty(), "{cli}");
        assert!(!cli.contains("MCP"), "{cli}");
        // Nothing else the project receives mentions it.
        for transport in Transport::ALL {
            assert!(!managed_sections(transport, Audiences::WITH_INTERNAL)
                .contains(LEARNED_MEMORY_HEADING));
        }
    }

    /// Every Learned Memory variant: (part, transport, text).
    fn learned_variants() -> Vec<(LearnedPart, Transport, String)> {
        let mut out = Vec::new();
        for part in [LearnedPart::Base, LearnedPart::Training] {
            for transport in [Transport::Mcp, Transport::Cli] {
                out.push((part, transport, learned_memory_text(part, transport)));
            }
        }
        out
    }

    /// The text between `start` and the next `.` (a sentence part without a
    /// full stop in it).
    fn sentence_after<'a>(text: &'a str, start: &str) -> &'a str {
        let at = text
            .find(start)
            .unwrap_or_else(|| panic!("{start}: {text}"))
            + start.len();
        let rest = &text[at..];
        &rest[..rest.find('.').unwrap_or(rest.len())]
    }

    /// The tables of the generator name real actions, and the training
    /// split is a split of the action table.
    #[test]
    fn the_learned_memory_tables_name_actions_of_the_registry() {
        let action = |name: &str| LEARNED_MEMORY_ACTIONS.iter().any(|a| a.name == name);
        for name in TRAINING_ACTIONS
            .iter()
            .chain(&WORKS_WHILE_OFF)
            .chain(&MCP_DRY_RUN)
            .chain(CLI_EXAMPLE_ARGS.iter().map(|(n, _)| n))
            .chain(ACTION_NOTES.iter().map(|(n, _)| n))
        {
            assert!(
                action(name),
                "{name} is not an action of {LEARNED_MEMORY_TOOL}"
            );
        }
        let base = learned_memory_actions(LearnedPart::Base);
        let training = learned_memory_actions(LearnedPart::Training);
        assert_eq!(training.len(), TRAINING_ACTIONS.len());
        let deferred = LEARNED_MEMORY_ACTIONS
            .iter()
            .filter(|a| ax_capability::is_deferred_learned_memory_action(a.name))
            .count();
        assert_eq!(
            base.len() + training.len() + deferred,
            LEARNED_MEMORY_ACTIONS.len()
        );
        assert_eq!(
            ax_capability::get(LEARNED_MEMORY_TOOL).map(|c| c.actions),
            Some(LEARNED_MEMORY_ACTIONS)
        );
        for (name, args) in CLI_EXAMPLE_ARGS {
            let spec = LEARNED_MEMORY_ACTIONS
                .iter()
                .find(|a| a.name == name)
                .unwrap();
            let command = learned_memory_cli_command(spec).expect("a CLI command");
            assert!(command.ends_with(args), "{command}");
            assert!(command.starts_with(&format!("ax {}", spec.cli.unwrap())));
        }
    }

    /// P12 decision 9: every non-deferred learned action is named exactly
    /// where it is gated (base part: learned memory on; training part:
    /// training enabled), on MCP-mode surfaces by its action name and remote
    /// grant, on both by its CLI command.
    #[test]
    fn the_generated_sections_name_every_learned_action_where_gated() {
        for (part, transport, text) in learned_variants() {
            let other = match part {
                LearnedPart::Base => LearnedPart::Training,
                LearnedPart::Training => LearnedPart::Base,
            };
            let opening = match part {
                LearnedPart::Base => LEARNED_MEMORY_SECTION,
                LearnedPart::Training => LEARNED_MEMORY_TRAINING_SECTION,
            };
            assert!(text.starts_with(opening), "{text}");
            let label = format!("{part:?} {}", transport.label());
            for action in learned_memory_actions(part) {
                let command = learned_memory_cli_command(action).expect("a CLI command");
                assert!(text.contains(&format!("`{command}`")), "{label}: {command}");
                if transport == Transport::Mcp {
                    assert!(text.contains(&format!("`{}`", action.name)), "{label}");
                }
            }
            for action in learned_memory_actions(other) {
                let command = learned_memory_cli_command(action).expect("a CLI command");
                assert!(
                    !text.contains(&format!("`{command}`")),
                    "{label}: {command}"
                );
            }
            if transport == Transport::Mcp {
                let actions = learned_memory_actions(part);
                assert!(
                    text.contains(&format!("Remote grant: {}.", action_grants(&actions))),
                    "{label}"
                );
                let grants = sentence_after(&text, "Remote grant: ");
                for action in learned_memory_actions(other) {
                    assert!(
                        !grants.contains(&format!("`{}`", action.name)),
                        "{label}: {}",
                        action.name
                    );
                }
                for action in learned_memory_actions(part) {
                    let expected = format!("{} for ", grant_label(action.remote));
                    assert!(grants.contains(&expected), "{label}: {}", action.name);
                    if let Some(exception) = action.exception {
                        assert!(text.contains(exception), "{label}: {}", action.name);
                    }
                }
            } else {
                // The CLI-only variant names no MCP tool, action or route.
                assert!(!text.contains("MCP"), "{label}: {text}");
                assert!(workflow::backticked_tool_names(&text).is_empty(), "{label}");
                assert!(!text.contains("/v1/"), "{label}");
                for action in LEARNED_MEMORY_ACTIONS
                    .iter()
                    .filter(|a| a.name.contains('_'))
                {
                    assert!(
                        !text.contains(&format!("`{}`", action.name)),
                        "{label}: {}",
                        action.name
                    );
                }
            }
        }
        // The gating composes the parts: base alone, or base then training.
        let on = LearnedMemoryText::On;
        let with = LearnedMemoryText::WithTraining;
        assert_eq!(
            with.section().unwrap(),
            format!(
                "{} {}",
                on.section().unwrap(),
                learned_memory_text(LearnedPart::Training, Transport::Mcp)
            )
        );
        assert_eq!(
            with.cli_section().unwrap(),
            format!(
                "{} {}",
                on.cli_section().unwrap(),
                learned_memory_text(LearnedPart::Training, Transport::Cli)
            )
        );
        assert_eq!(LearnedMemoryText::Off.section(), None);
        assert_eq!(LearnedMemoryText::Off.cli_section(), None);
    }

    /// The deferred operations are named as deferred, with their step and
    /// reason, in the base part only, and never as a command.
    #[test]
    fn the_generated_sections_name_the_deferred_operations() {
        let deferred: Vec<&DeferredOperation> = DEFERRED_OPERATIONS
            .iter()
            .filter(|d| d.capability == LEARNED_MEMORY_TOOL)
            .collect();
        assert!(!deferred.is_empty());
        for (part, transport, text) in learned_variants() {
            let label = format!("{part:?} {}", transport.label());
            for op in &deferred {
                let named = match transport {
                    Transport::Cli => format!("ax {}", op.proposed_cli),
                    _ => format!("`{}`", op.action),
                };
                // Never a command in backticks: no such command exists.
                assert!(
                    !text.contains(&format!("`ax {}", op.proposed_cli)),
                    "{label}: {}",
                    op.proposed_cli
                );
                let step = format!("deferred to {}: {}", op.step, op.reason);
                if part == LearnedPart::Base {
                    assert!(text.contains(&named), "{label}: {named}");
                    assert!(text.contains(&step), "{label}: {step}");
                    assert!(
                        text.contains(&format!("`{}`", DEFERRED_ERROR.as_str())),
                        "{label}"
                    );
                } else {
                    assert!(!text.contains(&step), "{label}: {step}");
                }
            }
            // P12-SV-F02: an unsupported operation (`doctor`) is named as
            // unsupported with its reason, never as deferred to a step.
            for op in UNSUPPORTED_OPERATIONS
                .iter()
                .filter(|u| u.capability == LEARNED_MEMORY_TOOL)
            {
                let named = match transport {
                    Transport::Cli => format!("ax {}", op.proposed_cli),
                    _ => format!("`{}`", op.action),
                };
                let why = format!("{named} (unsupported, not planned: {})", op.reason);
                if part == LearnedPart::Base {
                    assert!(text.contains(&why), "{label}: {why}");
                } else {
                    assert!(!text.contains(&why), "{label}: {why}");
                }
            }
        }
    }

    /// OD-30 answer 1: the MCP-mode section names the generic REST route of
    /// the tool, and no text says the route is missing.
    #[test]
    fn the_learned_memory_section_names_the_generic_rest_route() {
        let route = ax_capability::get(LEARNED_MEMORY_TOOL)
            .and_then(ax_capability::rest_route)
            .expect("served remotely");
        assert_eq!(
            route,
            ax_capability::GENERIC_TOOL_ROUTE.replace("{tool}", LEARNED_MEMORY_TOOL)
        );
        let base = learned_memory_text(LearnedPart::Base, Transport::Mcp);
        assert!(base.contains(&format!("`POST {route}`")), "{base}");
        for (_, _, text) in learned_variants() {
            assert!(!text.contains("no dedicated REST route"), "{text}");
            assert!(!text.contains("/projects/{project}/mcp"), "{text}");
        }
    }

    /// Every `ax …` command the generated sections name is also named by the
    /// CLI reference, which the clap checker of `ax-cli`
    /// (`instructions_cli_tests`) walks, so the seeded commands are checked
    /// against the clap tree as well.
    #[test]
    fn every_learned_memory_command_is_in_the_cli_reference() {
        let cli_reference = reference::reference(Transport::Cli, &|_| true);
        for (_, _, text) in learned_variants() {
            for span in text.split('`').skip(1).step_by(2) {
                if span.starts_with("ax ") {
                    assert!(
                        cli_reference.contains(&format!("`{span}`")),
                        "`{span}` is not in the CLI reference"
                    );
                }
            }
        }
    }

    #[test]
    fn the_learned_memory_sections_hold_no_secret_or_host() {
        for (_, _, text) in learned_variants() {
            assert!(!text.contains("http://") && !text.contains("https://"));
            assert!(!text.contains("Bearer"), "{text}");
            assert!(!text.contains("axc_"), "{text}");
            let longest = text
                .split(|c: char| !c.is_ascii_alphanumeric())
                .map(str::len)
                .max()
                .unwrap_or(0);
            assert!(longest < 32, "a token-like run of {longest}");
        }
    }

    #[test]
    fn every_tool_the_sections_name_is_registered() {
        for transport in Transport::ALL {
            let text = managed_sections(transport, Audiences::WITH_INTERNAL);
            for id in workflow::backticked_tool_names(&text) {
                assert!(ax_capability::get(id).is_some(), "{id}");
            }
        }
    }
}

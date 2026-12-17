//! MCP reference (spec P03.C): discovery through `tools/list` and the
//! discovery tiers of the registry, invocation through `tools/call`, and how a
//! failure looks.
//!
//! "MCP" here is the local ax MCP server (stdio, or its shared daemon). Tools
//! the registry marks remote-only are served only by a configured remote host,
//! over MCP on HTTP; the REST reference covers that route.
//!
//! Sources mirrored here:
//! - discovery tiers and the `AX_MCP_TOOLS` grammar: `ax-mcp/src/tool_filter.rs`
//!   (`resolve_tool_allowlist_from`, `tool_allowed`);
//! - which listed tools need project policy: `ToolHandler::list_tools` in
//!   `ax-mcp/src/tools.rs`;
//! - the failure shape: `ax-mcp/src/server.rs` (`wrap_call_tool_result`,
//!   `call_tool_and_wrap_as` building the value with `tools::error_value`) and
//!   the `unknown tool` arm of `ToolHandler::call_tool`;
//! - the error data key: `ax_mcp::tools::ERROR_DATA_KEY` ([`ERROR_DATA_KEY`]
//!   here; ax-policy cannot depend on ax-mcp, so
//!   `ax-mcp/tests/instructions_transports.rs` pins that the two agree).
//! - the structured error body of `ax_intelligence`:
//!   `ax-intelligence/src/dispatch.rs` (`failure`).

use ax_capability::deferred::DEFERRED_ERROR;
use ax_capability::{ActionSpec, Capability, Discovery, ErrorCode, RemoteTier, CAPABILITIES};

use super::super::{sections, Transport};
use super::{exceptions_section, feature_on, ids, list_line, meaning, no_features, FEATURE_OFF};

/// The environment variable that widens `tools/list`
/// (`ax_mcp::tool_filter::MCP_TOOLS_ENV`).
pub const TOOLS_ENV: &str = "AX_MCP_TOOLS";

/// The MCP method that lists the tools a server offers.
pub const LIST_METHOD: &str = "tools/list";

/// Listed by `tools/list` only when the project has policy
/// (`ToolHandler::list_tools`).
const LISTED_WITH_POLICY: &[&str] = &["ax_rules", "ax_skill", "ax_guard"];

/// The `structuredContent` key of a failed call's taxonomy code
/// (`ax_mcp::tools::ERROR_DATA_KEY`).
pub const ERROR_DATA_KEY: &str = "errorData";

/// Tools whose failure text is a JSON object with an error code.
const STRUCTURED_ERRORS: &[&str] = &["ax_intelligence"];

const REMOTE_ONLY: &str =
    "remote-only: served only by a configured remote host (MCP over HTTP, see the REST reference)";

/// Whether the local MCP server can serve the tool, whatever the features.
fn served(cap: &Capability) -> bool {
    // `ax_admin` is on remote MCP only (`ADMIN_LOCAL_MCP_EXCEPTION`): the
    // local stdio server does not dispatch it, so it is not callable here.
    !matches!(cap.remote, RemoteTier::RemoteOnly(_)) && cap.cli.tool
}

/// Why the tool is not reachable over local MCP with these features.
pub fn unavailable_reason(
    cap: &Capability,
    feature_enabled: &dyn Fn(&str) -> bool,
) -> Option<&'static str> {
    if !served(cap) {
        Some(REMOTE_ONLY)
    } else if !feature_on(cap, feature_enabled) {
        Some(FEATURE_OFF)
    } else {
        None
    }
}

fn reachable<'a>(
    feature_enabled: &'a dyn Fn(&str) -> bool,
) -> impl Iterator<Item = &'static Capability> + 'a {
    CAPABILITIES
        .iter()
        .filter(move |c| unavailable_reason(c, feature_enabled).is_none())
}

/// The `tools/call` request for one tool; `None` for a remote-only tool.
pub fn invocation(cap: &Capability) -> Option<String> {
    served(cap).then(|| {
        format!(
            "tools/call {{\"name\": \"{}\", \"arguments\": <object>}}",
            cap.id
        )
    })
}

/// Tools the local MCP server cannot serve with these features.
pub fn exceptions(feature_enabled: &dyn Fn(&str) -> bool) -> Vec<&'static str> {
    CAPABILITIES
        .iter()
        .filter(|c| unavailable_reason(c, feature_enabled).is_some())
        .map(|c| c.id)
        .collect()
}

pub fn discovery_text() -> String {
    discovery_text_for(&no_features)
}

pub fn discovery_text_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("### Discovery (MCP)\n");
    out.push_str(&format!(
        "- Send `{LIST_METHOD}` to the ax MCP server. Each entry has the tool `name`, a `description` and its `inputSchema`.\n",
    ));
    let with_policy: Vec<String> = LISTED_WITH_POLICY
        .iter()
        .filter(|id| ax_capability::get(id).is_some())
        .map(|id| id.to_string())
        .collect();
    if !with_policy.is_empty() {
        out.push_str(&format!(
            "- {} are listed only when the project has policy.\n",
            with_policy.join(", ")
        ));
    }
    out.push_str(&format!(
        "- `{TOOLS_ENV}` in the MCP server's environment widens the list: unset or empty lists the core tools only; `all` or `*` lists every tool; a comma-separated list adds tools by short name (`ship,lsp`) or full name, case-insensitive. Core tools are always listed.\n",
    ));
    out.push_str(
        "- The filter only controls discovery: a tool missing from `tools/list` is still callable by name.\n",
    );
    let core = ids(reachable(feature_enabled).filter(|c| c.discovery == Discovery::Core));
    list_line(&mut out, "Core (listed by default)", &core);
    let gated = ids(reachable(feature_enabled).filter(|c| c.discovery == Discovery::GatedByDesign));
    list_line(
        &mut out,
        &format!("Gated by design (listed only through `{TOOLS_ENV}`)"),
        &gated,
    );
    let unlisted = ids(reachable(feature_enabled).filter(|c| c.discovery == Discovery::Unlisted));
    list_line(
        &mut out,
        &format!("Unlisted by default but callable (or opt in through `{TOOLS_ENV}`)"),
        &unlisted,
    );
    let policy = ids(reachable(feature_enabled).filter(|c| c.policy_referenced));
    list_line(&mut out, "Named by the shipped policy", &policy);
    if let Some(cap) = ax_capability::get(super::cli::CAPABILITIES_TOOL)
        .filter(|c| unavailable_reason(c, feature_enabled).is_none())
    {
        out.push_str(&format!(
            "- {} (callable by name) reports, per capability and action, its state here (available, disabled, unsupported, deferred, unavailable or prohibited), its mapping on each transport and the resolved transport order. It only reports: when a transport is unavailable or forbidden, switch to the next one yourself.\n",
            cap.id
        ));
    }
    if let Some(cap) = ax_capability::get(sections::LEARNED_MEMORY_TOOL)
        .filter(|c| unavailable_reason(c, feature_enabled).is_none())
    {
        let actions: Vec<&ActionSpec> = cap
            .actions
            .iter()
            .filter(|a| !ax_capability::is_deferred_learned_memory_action(a.name))
            .collect();
        out.push_str(&format!(
            "- {} actions, with the remote grant each needs (from its action table): {}.\n",
            cap.id,
            sections::action_grants(&actions)
        ));
        let deferred = sections::deferred_text(cap.id, Transport::Mcp);
        if !deferred.is_empty() {
            out.push_str(&format!(
                "- Operations of {} that are not built (a call answers `{}`): {deferred}.\n",
                cap.id,
                DEFERRED_ERROR.as_str()
            ));
        }
    }
    out
}

pub fn invocation_text() -> String {
    let mut out = String::from("### Invocation (MCP)\n");
    out.push_str(
        "- Send `tools/call` with `name` (the tool id) and `arguments` (a JSON object that matches the tool's `inputSchema`): `tools/call {\"name\": \"<tool id>\", \"arguments\": <object>}`.\n",
    );
    out.push_str(
        "- The reply has `content` (text parts the model reads), `isError`, and, when present, `structuredContent`.\n",
    );
    out.push_str(
        "- The server serves one project: a `projectPath` argument must identify that project. `session` names the chat (1 to 128 ASCII letters, digits or `-_.:`).\n",
    );
    out
}

pub fn errors_text() -> String {
    errors_text_for(&no_features)
}

pub fn errors_text_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("### Errors (MCP)\n");
    out.push_str(
        "- A failed call is an ordinary `tools/call` reply with `isError: true`; the reason is the text in `content` (also in `structuredContent.error`).\n",
    );
    out.push_str("- An unknown tool name fails the same way, with `unknown tool: <name>`.\n");
    let structured: Vec<String> = STRUCTURED_ERRORS
        .iter()
        .filter_map(|id| ax_capability::get(id))
        .filter(|c| unavailable_reason(c, feature_enabled).is_none())
        .map(|c| c.id.to_string())
        .collect();
    if !structured.is_empty() {
        out.push_str(&format!(
            "- {}: the failure text is a JSON object `{{\"error\": {{\"code\": \"<code>\", \"message\": \"<text>\"}}}}`. The code is that tool's own (for example `disabled`, `budget_exceeded`, `rate_limited`); its taxonomy code is in the error data below.\n",
            structured.join(", ")
        ));
    }
    let codes: Vec<String> = ErrorCode::ALL
        .iter()
        .map(|c| format!("`{}` ({})", c.as_str(), meaning(*c)))
        .collect();
    out.push_str(&format!(
        "- Error data: when the cause is known, `structuredContent` also carries `{ERROR_DATA_KEY}: {{\"code\": \"<code>\"}}` with a code of the stable error taxonomy; a failure whose cause is not known has no `{ERROR_DATA_KEY}`. A client that gets no `structuredContent` reads the text. Codes: {}.\n",
        codes.join("; ")
    ));
    // P03-R05-F07: how a refusal looks. The taxonomy code (P04-R02) is
    // carried as error data on top of these replies, not instead of them.
    out.push_str(
        "- Refusals today (BLOCKED: report and stop; never retry over another transport): `ax_guard` replies `\"allowed\": false` with `violations` (rule id and message); an ax agent hook denies a read or write through the client's own deny decision",
    );
    if let Some(codes) = super::intelligence_denials(feature_enabled) {
        out.push_str(&format!(
            "; `ax_intelligence` fails with the error code {codes}"
        ));
    }
    out.push_str(".\n");
    out
}

pub fn exceptions_text(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    exceptions_section("MCP", &|cap| unavailable_reason(cap, feature_enabled))
}

/// The MCP section: discovery, invocation, errors, exceptions.
pub fn reference(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("## ax over MCP\n\n");
    out.push_str(&discovery_text_for(feature_enabled));
    out.push('\n');
    out.push_str(&invocation_text());
    out.push('\n');
    out.push_str(&errors_text_for(feature_enabled));
    out.push('\n');
    out.push_str(&exceptions_text(feature_enabled));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P04-R04: the error data is on the wire since P04-R02 (stdio wiring in
    /// P04-R04), so the text no longer calls the taxonomy "not yet emitted";
    /// it names the key and every code.
    #[test]
    fn the_error_data_key_and_every_code_are_named() {
        let text = errors_text();
        assert!(!text.contains("not yet emitted"), "{text}");
        assert!(text.contains(&format!("`{ERROR_DATA_KEY}: {{\"code\": \"<code>\"}}`")));
        for code in ErrorCode::ALL {
            assert!(
                text.contains(&format!("`{}`", code.as_str())),
                "{}",
                code.as_str()
            );
        }
    }

    #[test]
    fn listed_with_policy_and_structured_error_tools_are_registered() {
        for id in LISTED_WITH_POLICY.iter().chain(STRUCTURED_ERRORS) {
            assert!(ax_capability::get(id).is_some(), "{id}");
        }
    }

    #[test]
    fn remote_only_tools_are_exceptions_with_their_reason() {
        for cap in CAPABILITIES {
            if matches!(cap.remote, RemoteTier::RemoteOnly(_)) {
                assert_eq!(unavailable_reason(cap, &|_| true), Some(REMOTE_ONLY));
                assert_eq!(invocation(cap), None);
            }
        }
    }

    #[test]
    fn every_reachable_tool_is_in_exactly_one_discovery_tier() {
        let text = discovery_text_for(&|_| true);
        for cap in reachable(&|_| true) {
            assert!(text.contains(cap.id), "{}", cap.id);
        }
    }
}

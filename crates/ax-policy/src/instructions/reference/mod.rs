//! Transport-specific reference instructions (spec P03.C–E), generated from the
//! capability registry (`ax_capability::CAPABILITIES`) and its error taxonomy
//! (`ax_capability::ErrorCode`).
//!
//! Nothing here lists tools by hand: every tool id, native subcommand and REST
//! route comes from the registry, in registry order. The few facts the registry
//! does not hold (the `AX_MCP_TOOLS` grammar, the `ax` lookup order, the HTTP
//! status codes the remote host serves today) are written once in the
//! transport module that renders them, each with the source it mirrors.
//!
//! A transport module answers four questions:
//! - discovery: how an agent finds what it can call;
//! - invocation: how it calls one operation;
//! - errors: how a failure looks (exit codes, `isError`, HTTP status);
//! - exceptions: which registered operations it cannot reach there, and why.
//!
//! [`invocation`] ignores Cargo features: it says whether a transport can reach
//! an operation at all. The rendered text and [`exceptions_for`] also drop
//! operations whose feature is off in this build.

use ax_capability::{Capability, ErrorCode, CAPABILITIES};

use super::Transport;

pub mod cli;
pub mod mcp;
pub mod rest;
pub mod vendors;

/// How one operation is called on `transport`, or `None` when that transport
/// cannot reach it (whatever the build's features).
pub fn invocation(capability_id: &str, transport: Transport) -> Option<String> {
    let cap = ax_capability::get(capability_id)?;
    match transport {
        Transport::Mcp => mcp::invocation(cap),
        Transport::Cli => cli::invocation(cap),
        Transport::Rest => rest::invocation(cap),
    }
}

/// Registered operations `transport` cannot reach with these features, in
/// registry order.
pub fn exceptions_for(
    transport: Transport,
    feature_enabled: &dyn Fn(&str) -> bool,
) -> Vec<&'static str> {
    match transport {
        Transport::Mcp => mcp::exceptions(feature_enabled),
        Transport::Cli => cli::exceptions(feature_enabled),
        Transport::Rest => rest::exceptions(feature_enabled),
    }
}

/// The full reference section for one transport: discovery, invocation,
/// errors, then the exceptions (always last).
pub fn reference(transport: Transport, feature_enabled: &dyn Fn(&str) -> bool) -> String {
    match transport {
        Transport::Mcp => mcp::reference(feature_enabled),
        Transport::Cli => cli::reference(feature_enabled),
        Transport::Rest => rest::reference(feature_enabled),
    }
}

/// The label of the last tool-reference group: tools the shipped policy
/// names that no workflow step uses.
pub const POLICY_GROUP: &str = "Also named by the shipped policy";

/// How `cap` is named on `transport` in a short list, in backticks: the tool
/// id on MCP and REST, the native subcommand or `ax tool <id>` on the CLI.
/// `None` when the transport cannot reach it at all.
fn short_name(cap: &Capability, transport: Transport) -> Option<String> {
    match transport {
        Transport::Mcp => mcp::invocation(cap).map(|_| format!("`{}`", cap.id)),
        Transport::Cli => match cap.cli.native {
            Some(native) => Some(format!("`ax {native}`")),
            None => cap.cli.tool.then(|| format!("`ax tool {}`", cap.id)),
        },
        Transport::Rest => rest::invocation(cap).map(|_| format!("`{}`", cap.id)),
    }
}

/// The tools an agent needs most, grouped: the operations of each workflow
/// ([`super::workflow::WORKFLOWS`], by title, in workflow order), then the
/// other tools the shipped policy names ([`POLICY_GROUP`]). Each tool once,
/// where it first occurs; tools `transport` cannot reach or whose feature is
/// off are left out. Generated: there is no hand-written tool list.
pub fn tool_groups(
    transport: Transport,
    feature_enabled: &dyn Fn(&str) -> bool,
) -> Vec<(&'static str, Vec<String>)> {
    let mut seen: Vec<&str> = Vec::new();
    let mut name = |cap: &'static Capability| -> Option<String> {
        if seen.contains(&cap.id) || !feature_on(cap, feature_enabled) {
            return None;
        }
        let named = short_name(cap, transport)?;
        seen.push(cap.id);
        Some(named)
    };
    let mut groups = Vec::new();
    for workflow in super::workflow::WORKFLOWS {
        let names: Vec<String> = workflow
            .steps
            .iter()
            .filter_map(|step| step.operation)
            .filter_map(ax_capability::get)
            .filter_map(&mut name)
            .collect();
        if !names.is_empty() {
            groups.push((workflow.title, names));
        }
    }
    let policy: Vec<String> = CAPABILITIES
        .iter()
        .filter(|c| c.policy_referenced)
        .filter_map(&mut name)
        .collect();
    if !policy.is_empty() {
        groups.push((POLICY_GROUP, policy));
    }
    groups
}

/// The tool reference the seeded blocks and the MCP server instructions
/// carry: one bullet per [`tool_groups`] group, then where to find every
/// other operation. Markdown.
pub fn tool_reference(transport: Transport, feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = format!(
        "**Tool reference ({}):** generated from the capability registry, by workflow.\n",
        transport.label()
    );
    for (title, names) in tool_groups(transport, feature_enabled) {
        out.push_str(&format!("- {title}: {}.\n", names.join(", ")));
    }
    out.push_str(&format!(
        "- Every other operation: {}. The full reference for every transport: `{} --transport all` (`--json` for JSON).\n",
        super::sections::discovery_hint_for(transport, feature_enabled),
        cli::REFERENCE_COMMAND
    ));
    out
}

/// The CLI lifecycle line of the CLI-only templates: the CLI names of the
/// turn-start, exploration, guard and memory workflows in order, always-built
/// tools only.
pub fn cli_lifecycle() -> String {
    use super::workflow::{GUARD_BEFORE_WRITE, MEMORY, STRUCTURAL_EXPLORATION, TURN_START};
    let order = [
        TURN_START.title,
        STRUCTURAL_EXPLORATION.title,
        GUARD_BEFORE_WRITE.title,
        MEMORY.title,
    ];
    let steps: Vec<String> = tool_groups(Transport::Cli, &no_features)
        .into_iter()
        .filter(|(title, _)| order.contains(title))
        .map(|(title, names)| format!("{title}: {}", names.join(", ")))
        .collect();
    format!(
        "CLI lifecycle (no MCP; generated from the capability registry): {}.",
        steps.join(" → ")
    )
}

/// The reference `ax instructions` prints: the compact bootstrap when every
/// transport is asked for, then the full reference of each transport in
/// `transports`, for the features of the build that renders it.
pub fn reference_document(
    transports: &[Transport],
    feature_enabled: &dyn Fn(&str) -> bool,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if transports.len() == Transport::ALL.len() {
        parts.push(super::bootstrap::compact_bootstrap_for(feature_enabled));
        parts.push(super::sections::fallback_order_for(feature_enabled));
    }
    for transport in transports {
        parts.push(reference(*transport, feature_enabled));
    }
    let mut out = parts
        .iter()
        .map(|p| p.trim_end())
        .collect::<Vec<_>>()
        .join("\n\n");
    out.push('\n');
    out
}

/// The `ax_intelligence` error codes that are refusals (policy, permission
/// or privacy), as `ax-intelligence/src/error.rs` (`IntelligenceError::code`)
/// spells them. Named only when the intelligence feature is built.
pub const INTELLIGENCE_DENIAL_CODES: [&str; 5] = [
    "permission_denied",
    "provider_not_allowed",
    "blocked_secret",
    "offline_mode",
    "disabled",
];

/// The `ax_intelligence` refusal codes, when its feature is on.
pub(crate) fn intelligence_denials(feature_enabled: &dyn Fn(&str) -> bool) -> Option<String> {
    let cap = ax_capability::get("ax_intelligence")?;
    feature_on(cap, feature_enabled).then(|| {
        INTELLIGENCE_DENIAL_CODES
            .iter()
            .map(|c| format!("`{c}`"))
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// The heading every exceptions section starts with. Renderers put it last.
pub(crate) const EXCEPTIONS_HEADING: &str = "Not available here";

/// Feature set of a build without optional features; what the no-argument
/// `*_text()` functions render.
pub(crate) fn no_features(_: &str) -> bool {
    false
}

/// Every Cargo feature the capability registry names, sorted, once each.
pub fn registry_features() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = CAPABILITIES.iter().filter_map(|c| c.feature).collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// Whether the capability's Cargo feature, if it has one, is on.
pub(crate) fn feature_on(cap: &Capability, feature_enabled: &dyn Fn(&str) -> bool) -> bool {
    match cap.feature {
        Some(feature) => feature_enabled(feature),
        None => true,
    }
}

/// The reason given for an operation whose feature is off.
pub(crate) const FEATURE_OFF: &str = "its feature is not built into this ax";

/// One bullet with a comma-separated list, `none` when empty.
pub(crate) fn list_line(out: &mut String, label: &str, items: &[String]) {
    out.push_str("- ");
    out.push_str(label);
    out.push_str(": ");
    if items.is_empty() {
        out.push_str("none");
    } else {
        out.push_str(&items.join(", "));
    }
    out.push('\n');
}

/// Ids of `caps`, as owned strings for [`list_line`].
pub(crate) fn ids<'a>(caps: impl Iterator<Item = &'a Capability>) -> Vec<String> {
    caps.map(|c| c.id.to_string()).collect()
}

/// The exceptions section: one bullet per reason, reasons in the order they
/// first occur in the registry, ids in registry order.
pub(crate) fn exceptions_section(
    title: &str,
    reason_of: &dyn Fn(&Capability) -> Option<&'static str>,
) -> String {
    let mut groups: Vec<(&'static str, Vec<String>)> = Vec::new();
    for cap in CAPABILITIES {
        let Some(reason) = reason_of(cap) else {
            continue;
        };
        match groups.iter_mut().find(|(r, _)| *r == reason) {
            Some((_, list)) => list.push(cap.id.to_string()),
            None => groups.push((reason, vec![cap.id.to_string()])),
        }
    }
    let mut out = format!("### {EXCEPTIONS_HEADING} ({title})\n");
    if groups.is_empty() {
        out.push_str("- Every registered operation is reachable.\n");
    }
    for (reason, list) in &groups {
        list_line(&mut out, &format!("Not reachable, {reason}"), list);
    }
    out
}

/// What a taxonomy code means, for the error sections. Exhaustive, so a new
/// code cannot be added to the registry without a sentence here.
pub(crate) fn meaning(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::Unsupported => "the operation does not exist in this build or version",
        ErrorCode::Disabled => "the feature exists but is switched off",
        ErrorCode::Unavailable => "a dependency cannot serve the call now",
        ErrorCode::Unauthenticated => "no valid credential",
        ErrorCode::Unauthorised => "a valid credential without the grant or scope",
        ErrorCode::Prohibited => "refused by policy, whoever asks",
        ErrorCode::Invalid => "the arguments or configuration are wrong",
        ErrorCode::Conflict => "the call conflicts with the current state",
        ErrorCode::TimeoutUncertain => "timed out or cancelled; whether it took effect is unknown",
        ErrorCode::Internal => "a fault in ax itself",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn all_on(_: &str) -> bool {
        true
    }

    fn all_off(_: &str) -> bool {
        false
    }

    /// The three transports, built fresh each time (`Transport` need not be `Copy`).
    fn transport(i: usize) -> Transport {
        match i {
            0 => Transport::Mcp,
            1 => Transport::Cli,
            _ => Transport::Rest,
        }
    }

    const FEATURE_SETS: [fn(&str) -> bool; 2] = [all_on, all_off];

    /// Every `ax_…` word in `text`.
    fn tool_ids(text: &str) -> Vec<String> {
        text.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
            .filter(|w| w.starts_with("ax_"))
            .map(str::to_string)
            .collect()
    }

    /// The text before the exceptions section.
    fn body(text: &str) -> &str {
        let marker = format!("### {EXCEPTIONS_HEADING}");
        text.split(marker.as_str()).next().unwrap_or(text)
    }

    #[test]
    fn every_named_id_is_registered() {
        for i in 0..3 {
            for features in FEATURE_SETS {
                let text = reference(transport(i), &features);
                for id in tool_ids(&text) {
                    assert!(
                        ax_capability::get(&id).is_some(),
                        "transport {i}: {id} is not in the registry"
                    );
                }
            }
        }
    }

    #[test]
    fn ids_outside_the_exceptions_are_reachable_on_that_transport() {
        for i in 0..3 {
            for features in FEATURE_SETS {
                let text = reference(transport(i), &features);
                let unreachable = exceptions_for(transport(i), &features);
                for id in tool_ids(body(&text)) {
                    assert!(
                        !unreachable.contains(&id.as_str()),
                        "transport {i}: {id} is named as callable but is an exception"
                    );
                }
            }
        }
    }

    #[test]
    fn exceptions_section_names_every_exception() {
        for i in 0..3 {
            for features in FEATURE_SETS {
                let text = reference(transport(i), &features);
                let marker = format!("### {EXCEPTIONS_HEADING}");
                let section = text
                    .split(marker.as_str())
                    .nth(1)
                    .expect("exceptions section");
                let named: BTreeSet<String> = tool_ids(section).into_iter().collect();
                let expected: BTreeSet<String> = exceptions_for(transport(i), &features)
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                assert_eq!(named, expected, "transport {i}");
            }
        }
    }

    #[test]
    fn invocation_is_none_exactly_for_the_exceptions() {
        for i in 0..3 {
            let unreachable = exceptions_for(transport(i), &all_on);
            for cap in CAPABILITIES {
                assert_eq!(
                    invocation(cap.id, transport(i)).is_none(),
                    unreachable.contains(&cap.id),
                    "transport {i}: {}",
                    cap.id
                );
            }
        }
        assert_eq!(invocation("ax_no_such_tool", Transport::Mcp), None);
    }

    #[test]
    fn a_feature_that_is_off_is_an_exception_everywhere() {
        for i in 0..3 {
            let unreachable = exceptions_for(transport(i), &all_off);
            for cap in CAPABILITIES.iter().filter(|c| c.feature.is_some()) {
                assert!(unreachable.contains(&cap.id), "transport {i}: {}", cap.id);
            }
        }
    }

    /// Every word of the REST reference that starts with `/`.
    fn rest_paths(text: &str) -> BTreeSet<String> {
        text.split(|c: char| c.is_whitespace() || c == '`' || c == '(')
            .filter(|w| w.starts_with('/'))
            .map(|w| w.trim_end_matches([',', '.', ':', ';', ')']).to_string())
            .collect()
    }

    /// The routes every build serves beside the registry's own mappings:
    /// MCP over HTTP, the generic tool route and the OpenAPI document (P12
    /// decision 4).
    fn fixed_routes() -> BTreeSet<String> {
        BTreeSet::from([
            rest::MCP_ROUTE.to_string(),
            ax_capability::GENERIC_TOOL_ROUTE.to_string(),
            ax_capability::OPENAPI_ROUTE.to_string(),
        ])
    }

    #[test]
    fn rest_paths_are_the_registry_routes_and_the_mcp_route() {
        let mut expected: BTreeSet<String> = fixed_routes();
        for cap in CAPABILITIES {
            if let Some(mapping) = cap.rest {
                expected.insert(mapping.path.to_string());
                if let Some(doc) = rest::openapi_path(mapping.path) {
                    expected.insert(doc.to_string());
                }
            }
        }
        assert_eq!(rest_paths(&reference(Transport::Rest, &all_on)), expected);

        let mut without_features: BTreeSet<String> = fixed_routes();
        for cap in CAPABILITIES.iter().filter(|c| c.feature.is_none()) {
            if let Some(mapping) = cap.rest {
                without_features.insert(mapping.path.to_string());
            }
        }
        assert_eq!(
            rest_paths(&reference(Transport::Rest, &all_off)),
            without_features
        );
    }

    #[test]
    fn cli_native_commands_are_the_registry_natives() {
        for features in FEATURE_SETS {
            let text = reference(Transport::Cli, &features);
            let line = text
                .lines()
                .find(|l| l.starts_with(cli::NATIVE_LABEL))
                .expect("native subcommand line");
            let named: BTreeSet<String> = line
                .split('`')
                .filter_map(|seg| seg.strip_prefix("ax "))
                .map(str::to_string)
                .collect();
            let expected: BTreeSet<String> = CAPABILITIES
                .iter()
                .filter(|c| feature_on(c, &features))
                .filter_map(|c| c.cli.native)
                .map(str::to_string)
                .collect();
            assert_eq!(named, expected);
        }
    }

    #[test]
    fn output_holds_no_host_and_no_secret() {
        for i in 0..3 {
            let text = reference(transport(i), &all_on);
            assert!(!text.contains("http://"), "transport {i}");
            assert!(!text.contains("https://"), "transport {i}");
            for (at, _) in text.match_indices("Bearer ") {
                assert!(
                    text[at + "Bearer ".len()..].starts_with("<token>"),
                    "transport {i}: a bearer value that is not the placeholder"
                );
            }
            let longest = text
                .split(|c: char| !c.is_ascii_alphanumeric())
                .map(str::len)
                .max()
                .unwrap_or(0);
            assert!(longest < 32, "transport {i}: a token-like run of {longest}");
        }
    }

    #[test]
    fn output_is_deterministic() {
        for i in 0..3 {
            for features in FEATURE_SETS {
                assert_eq!(
                    reference(transport(i), &features),
                    reference(transport(i), &features)
                );
            }
        }
        assert_eq!(mcp::discovery_text(), mcp::discovery_text());
        assert_eq!(cli::invocation_text(), cli::invocation_text());
        assert_eq!(rest::errors_text(), rest::errors_text());
    }

    #[test]
    fn the_tool_reference_is_generated_from_the_registry_and_the_workflows() {
        for i in 0..3 {
            for features in FEATURE_SETS {
                let t = transport(i);
                let groups = tool_groups(t, &features);
                let unreachable = exceptions_for(t, &features);
                let mut named: Vec<String> = Vec::new();
                for (title, names) in &groups {
                    assert!(
                        *title == POLICY_GROUP
                            || super::super::workflow::WORKFLOWS
                                .iter()
                                .any(|w| w.title == *title),
                        "{title}"
                    );
                    named.extend(tool_ids(&names.join(" ")));
                }
                let unique: BTreeSet<&String> = named.iter().collect();
                assert_eq!(unique.len(), named.len(), "transport {i}: a tool twice");
                for id in &named {
                    assert!(ax_capability::get(id).is_some(), "{id}");
                    assert!(!unreachable.contains(&id.as_str()), "transport {i}: {id}");
                }
                // Every reachable tool the policy names is in the reference.
                for cap in CAPABILITIES.iter().filter(|c| c.policy_referenced) {
                    let reachable = !unreachable.contains(&cap.id);
                    let listed = named.iter().any(|n| n == cap.id)
                        || (t == Transport::Cli
                            && cap.cli.native.is_some_and(|n| {
                                groups.iter().any(|(_, g)| g.contains(&format!("`ax {n}`")))
                            }));
                    assert_eq!(listed, reachable, "transport {i}: {}", cap.id);
                }
                let text = tool_reference(t, &features);
                assert!(text.contains(&format!("`{} --transport all`", cli::REFERENCE_COMMAND)));
                assert_eq!(text, tool_reference(t, &features));
            }
        }
    }

    #[test]
    fn the_cli_lifecycle_names_cli_commands_only() {
        let line = cli_lifecycle();
        assert!(line.starts_with("CLI lifecycle (no MCP"), "{line}");
        for span in line.split('`').skip(1).step_by(2) {
            assert!(span.starts_with("ax "), "{span}");
        }
        for needle in [
            "`ax preflight`",
            "`ax explore`",
            "`ax sync`",
            "`ax remember`",
        ] {
            assert!(line.contains(needle), "{needle}: {line}");
        }
    }

    #[test]
    fn the_reference_document_holds_the_asked_transports() {
        let all = reference_document(&Transport::ALL, &all_on);
        for i in 0..3 {
            assert!(all.contains(reference(transport(i), &all_on).trim_end()));
        }
        assert!(all.contains("**Fallback order:**"));
        let mcp = reference_document(&[Transport::Mcp], &all_off);
        assert!(mcp.starts_with("## ax over MCP"), "{mcp}");
        assert!(!mcp.contains("## ax over REST"));
    }

    #[test]
    fn intelligence_denials_follow_the_feature() {
        assert!(intelligence_denials(&all_off).is_none());
        let codes = intelligence_denials(&all_on).expect("named with the feature");
        for code in INTELLIGENCE_DENIAL_CODES {
            assert!(codes.contains(&format!("`{code}`")), "{code}");
        }
    }

    #[test]
    fn every_taxonomy_code_is_documented() {
        let cli_text = cli::errors_text();
        let mcp_text = mcp::errors_text();
        for code in ErrorCode::ALL {
            assert!(cli_text.contains(code.as_str()), "{}", code.as_str());
            assert!(mcp_text.contains(code.as_str()), "{}", code.as_str());
        }
    }
}

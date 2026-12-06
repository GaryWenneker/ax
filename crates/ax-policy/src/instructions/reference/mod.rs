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

/// The heading every exceptions section starts with. Renderers put it last.
pub(crate) const EXCEPTIONS_HEADING: &str = "Not available here";

/// Feature set of a build without optional features; what the no-argument
/// `*_text()` functions render.
pub(crate) fn no_features(_: &str) -> bool {
    false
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
            .map(|w| {
                w.trim_end_matches(|c: char| matches!(c, ',' | '.' | ':' | ';' | ')'))
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn rest_paths_are_the_registry_routes_and_the_mcp_route() {
        let mut expected: BTreeSet<String> = BTreeSet::from([rest::MCP_ROUTE.to_string()]);
        for cap in CAPABILITIES {
            if let Some(mapping) = cap.rest {
                expected.insert(mapping.path.to_string());
                if let Some(doc) = rest::openapi_path(mapping.path) {
                    expected.insert(doc.to_string());
                }
            }
        }
        assert_eq!(rest_paths(&reference(Transport::Rest, &all_on)), expected);

        let mut without_features: BTreeSet<String> = BTreeSet::from([rest::MCP_ROUTE.to_string()]);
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
    fn every_taxonomy_code_is_documented() {
        let cli_text = cli::errors_text();
        let mcp_text = mcp::errors_text();
        for code in ErrorCode::ALL {
            assert!(cli_text.contains(code.as_str()), "{}", code.as_str());
            assert!(mcp_text.contains(code.as_str()), "{}", code.as_str());
        }
    }
}

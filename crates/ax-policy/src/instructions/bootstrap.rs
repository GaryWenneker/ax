//! The compact bootstrap (spec P03.G): a short block that tells an agent how
//! to find what it can call, instead of listing every tool.
//!
//! Every invocation and discovery string comes from the transport
//! references and the capability registry; nothing is hand-written here
//! except the connecting words. The MCP server appends it to its
//! `instructions` (P03-R05-F03), and `ax instructions` prints it before the
//! full reference. No seeded file carries it yet: the existing managed
//! blocks keep their full text, so file locations and markers stay as they
//! are (P05 decides which surface carries which text).

use super::sections::{discovery_hint_for, OFFLINE_PROTOCOL_PATH, OFFLINE_STEP, REFUSALS};
use super::{reference, Transport};

/// The most lines [`compact_bootstrap`] may have.
pub const MAX_LINES: usize = 15;

/// The operation every turn starts with.
const TURN_START_OPERATION: &str = "ax_preflight";

/// Where the full procedures live, as seeded by ax.
pub const FULL_PROCEDURES: &[&str] = &[
    "AGENTS.md",
    ".claude/rules/ax.md",
    ".agents/skills/ax-cli/SKILL.md",
    OFFLINE_PROTOCOL_PATH,
];

/// The turn-start operation as it is named on one transport: the MCP tool id
/// or the CLI native subcommand from the registry.
fn turn_start_name(transport: Transport) -> Option<String> {
    let cap = ax_capability::get(TURN_START_OPERATION)?;
    match transport {
        Transport::Mcp => reference::invocation(cap.id, transport).map(|_| cap.id.to_string()),
        Transport::Cli => cap.cli.native.map(|native| format!("ax {native}")),
        Transport::Rest => None,
    }
}

/// The discovery capability (`ax_capabilities`, P12 decision 5) as it is
/// called on each transport that reaches it, from the registry: the MCP
/// tool, the CLI native subcommand with `--json`, and the REST route. Per
/// OD-30 answer 4 it only reports the resolved transport order; the agent
/// switches transports itself.
fn capabilities_line(feature_enabled: &dyn Fn(&str) -> bool) -> Option<String> {
    let cap = ax_capability::get(reference::cli::CAPABILITIES_TOOL)
        .filter(|c| reference::feature_on(c, feature_enabled))?;
    let mut calls: Vec<String> = Vec::new();
    if reference::invocation(cap.id, Transport::Mcp).is_some() {
        calls.push(format!("`{}` (MCP)", cap.id));
    }
    if let Some(command) = reference::cli::capabilities_command(feature_enabled) {
        calls.push(format!("`{command}` (CLI)"));
    }
    if let Some(rest) = cap.rest {
        calls.push(format!("`{} {}` (REST)", rest.methods.join("|"), rest.path));
    }
    (!calls.is_empty()).then(|| {
        format!(
            "What you may call here, each operation's state and the resolved transport order: {}. It only reports; switch transports yourself.",
            calls.join(", ")
        )
    })
}

/// The compact bootstrap, at most [`MAX_LINES`] lines, Markdown, for a
/// build without optional features.
pub fn compact_bootstrap() -> String {
    compact_bootstrap_for(&reference::no_features)
}

/// [`compact_bootstrap`] for these features (the MCP server and
/// `ax instructions` pass the features they were built with).
pub fn compact_bootstrap_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut lines: Vec<String> = vec!["## ax".to_string()];
    let starts: Vec<String> = [Transport::Mcp, Transport::Cli]
        .into_iter()
        .filter_map(|t| turn_start_name(t).map(|name| format!("{} `{name}`", t.label())))
        .collect();
    lines.push(format!(
        "Start every turn with preflight, exactly once and before all other work ({}). It returns the rules, skills, memories and capabilities that apply now.",
        starts.join("; ")
    ));
    lines.push(
        "Discover what you may call on the first transport that is available and allowed:"
            .to_string(),
    );
    for transport in Transport::ALL {
        let note = match transport {
            Transport::Rest => " (only with a configured remote ax host)",
            _ => "",
        };
        lines.push(format!(
            "- {}{note}: {}.",
            transport.label(),
            discovery_hint_for(transport, feature_enabled)
        ));
    }
    if let Some(line) = capabilities_line(feature_enabled) {
        lines.push(line);
    }
    let mut chain: Vec<&str> = Transport::ALL.iter().map(|t| t.label()).collect();
    chain.push(OFFLINE_STEP);
    let refusals: Vec<String> = REFUSALS
        .iter()
        .map(|c| format!("`{}`", c.as_str()))
        .collect();
    lines.push(format!(
        "Fallback: {}, each only when the earlier ones are unavailable or forbidden. A refusal ({}) is BLOCKED, never a reason to switch.",
        chain.join(" → "),
        refusals.join(", ")
    ));
    lines.push(
        "That order is the default: never use a transport ax forbids for this project, not even the offline spool; preflight and `ax status` name the forbidden ones.".to_string(),
    );
    lines.push(
        "Keep the same session and turn ids on every transport and in offline events.".to_string(),
    );
    let places: Vec<String> = FULL_PROCEDURES.iter().map(|p| format!("`{p}`")).collect();
    lines.push(format!("Full procedures: {}.", places.join(", ")));
    lines.push(format!(
        "Full reference of every transport for the ax you run: `{} --transport all` (add --json for JSON).",
        reference::cli::REFERENCE_COMMAND
    ));
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn code_spans(text: &str) -> Vec<&str> {
        text.split('`').skip(1).step_by(2).collect()
    }

    #[test]
    fn the_bootstrap_fits_in_fifteen_lines() {
        let text = compact_bootstrap();
        assert!(text.lines().count() <= MAX_LINES, "{text}");
        assert!(text.lines().all(|l| l.chars().count() < 400), "{text}");
        assert_eq!(text, compact_bootstrap());
    }

    #[test]
    fn the_bootstrap_names_discovery_turn_start_and_fallback() {
        let text = compact_bootstrap();
        for needle in [
            "`tools/list`",
            "`ax tool --list`",
            "`ax_preflight`",
            "`ax preflight`",
            "exactly once",
            "MCP → CLI → REST → Offline spool",
            "BLOCKED",
            "never use a transport ax forbids",
            "`ax status`",
            "Full procedures:",
            "`ax instructions --transport all`",
        ] {
            assert!(text.contains(needle), "{needle}: {text}");
        }
    }

    #[test]
    fn every_tool_and_command_it_names_exists() {
        let text = compact_bootstrap();
        let natives: BTreeSet<String> = ax_capability::CAPABILITIES
            .iter()
            .filter_map(|c| c.cli.native)
            .map(|n| format!("ax {n}"))
            .collect();
        let error_codes: BTreeSet<&str> = ax_capability::ErrorCode::ALL
            .iter()
            .map(|c| c.as_str())
            .collect();
        let mut rest_paths = BTreeSet::from([
            reference::rest::MCP_ROUTE.to_string(),
            ax_capability::OPENAPI_ROUTE.to_string(),
        ]);
        for cap in ax_capability::CAPABILITIES {
            if let Some(rest) = cap.rest {
                rest_paths.insert(rest.path.to_string());
            }
            if let Some(doc) = cap.rest.and_then(|r| reference::rest::openapi_path(r.path)) {
                rest_paths.insert(doc.to_string());
            }
        }
        for span in code_spans(&text) {
            let other = span == reference::mcp::LIST_METHOD
                || error_codes.contains(span)
                || FULL_PROCEDURES.contains(&span);
            if span.starts_with("ax_") {
                assert!(
                    ax_capability::get(span).is_some(),
                    "{span} is not registered"
                );
            } else if span.starts_with("ax ") {
                // A native command may carry flags (`ax capabilities --json`).
                let command = span.split(" --").next().unwrap_or(span);
                assert!(
                    span == reference::cli::LIST_COMMAND
                        || span.starts_with(reference::cli::REFERENCE_COMMAND)
                        || natives.contains(command),
                    "{span} is neither `ax tool` discovery nor a registered native command"
                );
            } else if let Some(path) = span
                .strip_prefix("GET ")
                .or_else(|| span.strip_prefix("POST "))
            {
                assert!(rest_paths.contains(path), "{path} is not a served route");
            } else {
                assert!(other, "unexpected code span `{span}`");
            }
        }
    }

    #[test]
    fn the_discovery_strings_are_the_references_own() {
        let all_on = |_: &str| true;
        assert!(reference::reference(Transport::Mcp, &all_on)
            .contains(&format!("`{}`", reference::mcp::LIST_METHOD)));
        assert!(reference::reference(Transport::Cli, &all_on)
            .contains(&format!("`{}`", reference::cli::LIST_COMMAND)));
        assert!(reference::reference(Transport::Rest, &all_on).contains(reference::rest::MCP_ROUTE));
    }

    #[test]
    fn the_bootstrap_fits_with_every_feature_set() {
        let on = compact_bootstrap_for(&|_| true);
        assert!(on.lines().count() <= MAX_LINES, "{on}");
        assert!(on.contains("/v1/openapi/intelligence.json"));
        assert!(!compact_bootstrap().contains("/v1/openapi/"));
    }

    /// P12 decision 9, OD-30 answer 4: the bootstrap names the discovery
    /// capability on every transport, and says it only reports.
    #[test]
    fn the_bootstrap_names_the_capabilities_discovery() {
        for text in [compact_bootstrap(), compact_bootstrap_for(&|_| true)] {
            for needle in [
                "`ax_capabilities` (MCP)",
                "`ax capabilities --json` (CLI)",
                "`GET /v1/projects/{project}/capabilities` (REST)",
                "resolved transport order",
                "switch transports yourself",
                "`GET /v1/openapi.json`",
            ] {
                assert!(text.contains(needle), "{needle}: {text}");
            }
            assert!(text.lines().count() <= MAX_LINES, "{text}");
        }
    }

    #[test]
    fn the_bootstrap_carries_no_internal_governance() {
        let text = compact_bootstrap();
        for needle in ["Pink Gate", "rebase checkpoint", "phase boundary"] {
            assert!(!text.contains(needle), "{needle}");
        }
    }
}

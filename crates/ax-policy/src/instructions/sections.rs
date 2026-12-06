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

use ax_capability::ErrorCode;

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

fn codes(list: &[ErrorCode]) -> String {
    list.iter()
        .map(|c| format!("`{}`", c.as_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// How an agent discovers what a transport offers, in the words of the
/// transport reference.
pub fn discovery_hint(transport: Transport) -> String {
    match transport {
        Transport::Mcp => format!("`{}`", reference::mcp::LIST_METHOD),
        Transport::Cli => format!("`{}`", reference::cli::LIST_COMMAND),
        Transport::Rest => {
            let mut hints = vec![format!(
                "`{}` through `POST {}`",
                reference::mcp::LIST_METHOD,
                reference::rest::MCP_ROUTE
            )];
            for cap in ax_capability::CAPABILITIES {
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

/// The fallback order MCP → CLI → REST → offline spool, generated from
/// [`Transport::ALL`] and the transport references. A refusal is named as a
/// stop, never as a reason to fall back.
pub fn fallback_order() -> String {
    let mut chain: Vec<&str> = Transport::ALL.iter().map(|t| t.label()).collect();
    chain.push(OFFLINE_STEP);
    let mut out = format!(
        "**Fallback order:** {}. Take a step only when every earlier one is unavailable (not reachable, not installed or not configured, or the call failed with `{}`) or forbidden for this project or environment; skip a forbidden step entirely.\n",
        chain.join(" → "),
        FALLBACK_TRIGGER.as_str()
    );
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
            discovery_hint(*transport),
        ));
    }
    out.push_str(&format!(
        "{}. {OFFLINE_STEP} ({}): write offline events as `{OFFLINE_PROTOCOL_PATH}` describes; a pending event is not committed until ax imports it.\n",
        Transport::ALL.len() + 1,
        format!(
            "only when no transport works: {} are all unavailable or forbidden",
            listing(&Transport::ALL.map(|t| t.label()))
        ),
    ));
    out.push_str(&format!(
        "A refusal is not a fallback trigger: {} (a policy, permission or credential denial) is BLOCKED. Report it and stop that operation; never retry it over another transport or through the offline spool. After `{}`, check whether the call took effect before any retry.\n",
        codes(&REFUSALS),
        ErrorCode::TimeoutUncertain.as_str()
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

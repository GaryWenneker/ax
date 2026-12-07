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
            let mut hints = vec![format!(
                "`{}` through `POST {}`",
                reference::mcp::LIST_METHOD,
                reference::rest::MCP_ROUTE
            )];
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

/// The Learned Memory section (P05 decision 4, ADR-004). Seeded only into a
/// project where the learned memory provider is enabled
/// ([`learned_memory_enabled`]); every other project gets no Learned Memory
/// text at all. It names the operations on every transport (P06-R06-F04,
/// spec section 0.1): the MCP tool `ax_learned_memory`, the
/// `ax learned-memory` subcommands (checked against the clap tree by
/// `ax-cli`'s `instructions_cli_tests`) and, for REST, the MCP route, since
/// the tool has no dedicated REST route
/// (`ax_capability::LEARNED_MEMORY_REST_EXCEPTION`). This is the text for
/// MCP-mode surfaces; CLI-only surfaces get [`LEARNED_MEMORY_CLI_SECTION`],
/// which names no MCP tool (P06-C01-A-F10).
pub const LEARNED_MEMORY_SECTION: &str = "**Learned Memory:** This project enables the learned memory provider (`memoryProviders.providers.learned`). A result it returns is an advisory hypothesis, never authoritative: check it against the code graph, the approved spec or a stored memory before you act on it, never record it as a decision, fix or fact on its own, and when it disagrees with an authoritative source, the authoritative source wins. Operations: the MCP tool `ax_learned_memory` (actions `status`, `consolidate`, `show`, `conflicts`, `resolve`), or the CLI `ax learned-memory status`, `ax learned-memory consolidate --dry-run`, `ax learned-memory show <id>` and `ax learned-memory conflicts --state open`, each with `--json`; `ax learned-memory conflicts resolve <id> --resolution <text>` records a decision a person made. Reflection datasets: actions `dataset_list`, `dataset_show` and `dataset_validate` read with any project grant; `dataset_build` writes a dataset (pass `dryRun: true` to preview without writing) and always needs the admin grant remotely. On the CLI: `ax learned-memory dataset list`, `ax learned-memory dataset show <dataset_version>`, `ax learned-memory dataset validate <dataset_version>` and `ax learned-memory dataset build --dry-run` (without `--dry-run` it writes), each with `--json`. Datasets never leave the machine. Over REST, call `ax_learned_memory` through the remote MCP route; it has no dedicated REST route yet. Their results are advisory as well, never authoritative. `consolidate`, `resolve` and a writing `dataset_build` change the learned store; `consolidate`, `resolve` and `dataset_build` need the admin grant remotely. Training is optional and off by default: it needs an external trainer configured on the machine, and a trained adapter is a draft that nothing activates. Actions `hardware`, `train_status` and `feasibility` read with any project grant; `train` (starts a job in the background), `train_cancel` and `evaluate` (scores a dataset with the retrieval baseline and records the feasibility gate, `not_measured` until a learned model is measured) need the admin grant remotely. On the CLI: `ax learned-memory hardware`, `ax learned-memory train --dry-run`, `ax learned-memory train status`, `ax learned-memory train cancel <job_id>`, `ax learned-memory evaluate --dataset <dataset_version>` and `ax learned-memory feasibility`, each with `--json`. While the provider is off, only `status` and `hardware` work.";

/// The Learned Memory section for CLI-only surfaces: the same rules as
/// [`LEARNED_MEMORY_SECTION`], with the `ax learned-memory` commands only.
/// It names no MCP tool and no MCP route, as every CLI-only fragment.
pub const LEARNED_MEMORY_CLI_SECTION: &str = "**Learned Memory:** This project enables the learned memory provider (`memoryProviders.providers.learned`). A result it returns is an advisory hypothesis, never authoritative: check it against the code graph, the approved spec or a stored memory before you act on it, never record it as a decision, fix or fact on its own, and when it disagrees with an authoritative source, the authoritative source wins. Operations: `ax learned-memory status`, `ax learned-memory consolidate --dry-run`, `ax learned-memory show <id>` and `ax learned-memory conflicts --state open`, each with `--json`; `ax learned-memory conflicts resolve <id> --resolution <text>` records a decision a person made. Reflection datasets: `ax learned-memory dataset list`, `ax learned-memory dataset show <dataset_version>`, `ax learned-memory dataset validate <dataset_version>` and `ax learned-memory dataset build --dry-run` (without `--dry-run` it writes a dataset), each with `--json`. Datasets never leave the machine. Their results are advisory as well, never authoritative. `consolidate`, `resolve` and a writing `dataset build` change the learned store. Training is optional and off by default: it needs an external trainer configured on the machine, and a trained adapter is a draft that nothing activates. `ax learned-memory hardware` reports this machine and why training is off; `ax learned-memory train --dry-run` checks a job without starting it; `ax learned-memory train status` and `ax learned-memory train cancel <job_id>` follow a job; `ax learned-memory evaluate --dataset <dataset_version>` scores a dataset with the retrieval baseline and records the feasibility gate, which stays `not_measured` until a learned model is measured; `ax learned-memory feasibility` shows it. Each takes `--json`. While the provider is off, only `status` and `hardware` work.";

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

/// [`LEARNED_MEMORY_SECTION`] when `enabled`, else nothing.
pub fn learned_memory_section(enabled: bool) -> Option<&'static str> {
    enabled.then_some(LEARNED_MEMORY_SECTION)
}

/// [`LEARNED_MEMORY_CLI_SECTION`] when `enabled`, else nothing: for
/// CLI-only surfaces.
pub fn learned_memory_cli_section(enabled: bool) -> Option<&'static str> {
    enabled.then_some(LEARNED_MEMORY_CLI_SECTION)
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
            "remote MCP route",
            "advisory as well, never authoritative",
            // P08-R04: training and evaluation, off by default.
            "Training is optional and off by default",
            "external trainer configured on the machine",
            "`hardware`",
            "`train`",
            "`train_status`",
            "`train_cancel`",
            "`evaluate`",
            "`feasibility`",
            "`not_measured`",
            "`ax learned-memory hardware`",
            "`ax learned-memory train --dry-run`",
            "`ax learned-memory train status`",
            "`ax learned-memory train cancel <job_id>`",
            "`ax learned-memory evaluate --dataset <dataset_version>`",
            "`ax learned-memory feasibility`",
            "only `status` and `hardware` work",
        ] {
            assert!(text.contains(needle), "{needle}");
        }
        for id in workflow::backticked_tool_names(text) {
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
            // P08-R04: training and evaluation, off by default.
            "Training is optional and off by default",
            "external trainer configured on the machine",
            "`ax learned-memory hardware`",
            "`ax learned-memory train --dry-run`",
            "`ax learned-memory train status`",
            "`ax learned-memory train cancel <job_id>`",
            "`ax learned-memory evaluate --dataset <dataset_version>`",
            "`ax learned-memory feasibility`",
            "`not_measured`",
            "only `status` and `hardware` work",
        ] {
            assert!(cli.contains(needle), "{needle}");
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
        assert!(workflow::backticked_tool_names(cli).is_empty(), "{cli}");
        assert!(!cli.contains("MCP"), "{cli}");
        // Nothing else the project receives mentions it.
        for transport in Transport::ALL {
            assert!(!managed_sections(transport, Audiences::WITH_INTERNAL)
                .contains(LEARNED_MEMORY_HEADING));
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

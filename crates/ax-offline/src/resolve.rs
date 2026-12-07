//! Interface resolution (spec AX-SPEC-INTELLIGENCE-001 P04.A to P04.C; plan
//! P04 decisions 1 to 3).
//!
//! For one capability of the registry ([`ax_capability::CAPABILITIES`]),
//! [`resolve`] returns the transports that may carry it, in the configured
//! order, and every transport it left out with the reason. A transport is
//! listed only when it is:
//!
//! 1. permitted by the [`TransportConfig`] (a forbidden transport is not even
//!    probed, so it can never be tried: threat T7);
//! 2. able to carry the capability:
//!    - MCP: every registered capability;
//!    - CLI: the capability has a CLI mapping (`ax tool <id>` or a native
//!      subcommand, [`ax_capability::CliMapping`]);
//!    - REST: the capability has a REST route
//!      ([`ax_capability::rest_route`]): its dedicated mapping, or the
//!      generic `/v1/projects/{project}/tools/{tool}` route that every
//!      remotely served tool has (P12 decision 8). A tool that is not served
//!      remotely cites its stated exception, if it has one;
//!    - offline: the call writes and the capability is one the spool has
//!      event types for ([`SPOOL_CAPABILITIES`]). Reads are never spooled;
//! 3. available according to the caller's [`Probe`]: an MCP connection, a
//!    resolved `ax` executable (on PATH or elsewhere, resolved by the
//!    caller), a configured remote host and a token for REST (without a host
//!    REST is unavailable, ADR-003), a writable spool.
//!
//! This module does no I/O: every fact about the environment comes from the
//! probe. It only reports the order: it never switches transports for the
//! caller (owner decision OD-30, answer 4). Agents read the resolved order
//! from discovery and switch themselves.

use std::fmt;
use std::path::PathBuf;

use ax_capability::{rest_route, ActionWrites, Capability, ErrorCode, CAPABILITIES};

use crate::config::TransportConfig;
use crate::model::EventType;
use crate::transport::Transport;

/// Capabilities the offline spool can carry, with the event types a call
/// becomes. Kept conservative: only operations whose events the importer
/// applies as the same operation. Everything else is never spooled.
pub const SPOOL_CAPABILITIES: &[(&str, &[EventType])] = &[
    (
        "ax_remember",
        &[
            EventType::MemoryCreated,
            EventType::DecisionRecorded,
            EventType::LessonLearned,
        ],
    ),
    (
        "ax_session",
        &[
            EventType::SessionStarted,
            EventType::SessionUpdated,
            EventType::SessionCompleted,
        ],
    ),
];

/// The event types the spool records for `capability_id`; `None` when the
/// spool does not carry it.
pub fn spool_event_types(capability_id: &str) -> Option<&'static [EventType]> {
    SPOOL_CAPABILITIES
        .iter()
        .find(|(id, _)| *id == capability_id)
        .map(|(_, types)| *types)
}

/// What the caller knows about the environment. ax-offline does no network
/// or process I/O itself: the caller answers these questions, and only for
/// transports the configuration permits.
pub trait Probe {
    /// An MCP connection the caller holds (or can reach) now.
    fn mcp_connected(&self) -> bool;
    /// The `ax` executable the caller resolved, on PATH or outside it (for
    /// example with `ax_installer::ax_command::current()`, mapping its bare
    /// `ax` fallback to `None`). `None`: no usable executable.
    fn cli_executable(&self) -> Option<PathBuf>;
    /// The configured remote host, if any.
    fn rest_host(&self) -> Option<String>;
    /// Whether a token for that host is configured. Only its presence; the
    /// token never passes through here.
    fn rest_token_present(&self) -> bool;
    /// Whether the offline spool can be written.
    fn spool_writable(&self) -> bool {
        true
    }
}

/// A [`Probe`] with fixed answers, for callers that gathered the facts first
/// and for tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticProbe {
    pub mcp_connected: bool,
    pub cli_executable: Option<PathBuf>,
    pub rest_host: Option<String>,
    pub rest_token_present: bool,
    pub spool_writable: bool,
}

impl Default for StaticProbe {
    /// Nothing connected, no executable, no remote host; the spool writable.
    fn default() -> Self {
        Self {
            mcp_connected: false,
            cli_executable: None,
            rest_host: None,
            rest_token_present: false,
            spool_writable: true,
        }
    }
}

impl Probe for StaticProbe {
    fn mcp_connected(&self) -> bool {
        self.mcp_connected
    }

    fn cli_executable(&self) -> Option<PathBuf> {
        self.cli_executable.clone()
    }

    fn rest_host(&self) -> Option<String> {
        self.rest_host.clone()
    }

    fn rest_token_present(&self) -> bool {
        self.rest_token_present
    }

    fn spool_writable(&self) -> bool {
        self.spool_writable
    }
}

/// Why a transport is not in a [`Resolution`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exclusion {
    /// The configuration forbids it. It was not probed.
    Forbidden,
    /// It cannot carry this capability (no mapping, or a read for the
    /// spool). It was not probed.
    Unsupported(&'static str),
    /// Permitted and able, but the probe found it unavailable.
    Unavailable(&'static str),
}

impl Exclusion {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Forbidden => "forbidden",
            Self::Unsupported(_) => "unsupported",
            Self::Unavailable(_) => "unavailable",
        }
    }

    /// The taxonomy code this exclusion reports on its own.
    pub fn error_code(self) -> ErrorCode {
        match self {
            Self::Forbidden => ErrorCode::Prohibited,
            Self::Unsupported(_) => ErrorCode::Unsupported,
            Self::Unavailable(_) => ErrorCode::Unavailable,
        }
    }

    /// A short reason for logs and status output; never a value from the
    /// environment.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Forbidden => "forbidden by the transport configuration",
            Self::Unsupported(why) | Self::Unavailable(why) => why,
        }
    }
}

/// One transport left out, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Excluded {
    pub transport: Transport,
    pub reason: Exclusion,
}

/// The transports for one call of one capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub capability: &'static Capability,
    /// Whether the call changes state (the caller's classification).
    pub writes: bool,
    /// Permitted, able and available, most preferred first. Hand this to
    /// [`crate::transport::persist_in`] or
    /// [`crate::writer::Writer::persist_via`].
    pub transports: Vec<Transport>,
    /// Every other transport: forbidden ones in the default order after the
    /// ones the configured order lists.
    pub excluded: Vec<Excluded>,
    /// The executable the probe resolved, when the CLI is in `transports`.
    pub cli_executable: Option<PathBuf>,
}

impl Resolution {
    /// The most preferred transport, if any.
    pub fn first(&self) -> Option<Transport> {
        self.transports.first().copied()
    }

    /// The REST route of this capability when REST is in `transports`
    /// ([`ax_capability::rest_route`]), with `{project}` still to fill in.
    pub fn rest_route(&self) -> Option<String> {
        if self.transports.contains(&Transport::Rest) {
            rest_route(self.capability)
        } else {
            None
        }
    }

    /// Why `transport` was left out; `None` when it is in `transports`.
    pub fn exclusion(&self, transport: Transport) -> Option<Exclusion> {
        self.excluded
            .iter()
            .find(|e| e.transport == transport)
            .map(|e| e.reason)
    }

    /// The taxonomy code to report when no transport is left; `None` when
    /// one is. `unavailable` when an able, permitted transport is merely
    /// unavailable (it may come back); otherwise `prohibited` when the
    /// configuration forbade a transport that could have carried the call;
    /// otherwise `unsupported`.
    pub fn error_code(&self) -> Option<ErrorCode> {
        if !self.transports.is_empty() {
            return None;
        }
        if self
            .excluded
            .iter()
            .any(|e| matches!(e.reason, Exclusion::Unavailable(_)))
        {
            return Some(ErrorCode::Unavailable);
        }
        let forbidden_but_able = self.excluded.iter().any(|e| {
            e.reason == Exclusion::Forbidden
                && unsupported(self.capability, e.transport, self.writes).is_none()
        });
        Some(if forbidden_but_able {
            ErrorCode::Prohibited
        } else {
            ErrorCode::Unsupported
        })
    }
}

/// A capability that cannot be resolved at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    /// No such capability in the registry.
    Unsupported(String),
}

impl ResolveError {
    pub fn error_code(&self) -> ErrorCode {
        match self {
            Self::Unsupported(_) => ErrorCode::Unsupported,
        }
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(id) => write!(f, "unsupported: no capability `{id}`"),
        }
    }
}

impl std::error::Error for ResolveError {}

/// Why REST cannot carry a tool that has no REST route: it is not served
/// remotely, so neither a dedicated nor the generic route exists.
pub const NO_REST_ROUTE: &str = "no rest route: the tool is not served remotely";

/// Why `transport` cannot carry `capability`; `None` when it can.
fn unsupported(
    capability: &Capability,
    transport: Transport,
    writes: bool,
) -> Option<&'static str> {
    match transport {
        Transport::Mcp => None,
        Transport::Cli => {
            if capability.cli.tool || capability.cli.native.is_some() {
                None
            } else {
                Some("no cli mapping")
            }
        }
        // Every remotely served tool has a REST route: its dedicated one or
        // the generic tool route (P12 decision 8). A tool without one cites
        // its stated exception when it has one.
        Transport::Rest => {
            if rest_route(capability).is_some() {
                None
            } else {
                Some(capability.rest_exception.unwrap_or(NO_REST_ROUTE))
            }
        }
        Transport::Spool => {
            if !writes || matches!(capability.action_writes, ActionWrites::Never) {
                Some("reads are not spooled")
            } else if spool_event_types(capability.id).is_none() {
                Some("no offline event for this capability")
            } else {
                None
            }
        }
    }
}

/// Why `transport` is unavailable now; `None` when it is available. Sets
/// `cli_executable` when the probe resolved one.
fn unavailable(
    transport: Transport,
    probe: &dyn Probe,
    cli_executable: &mut Option<PathBuf>,
) -> Option<&'static str> {
    match transport {
        Transport::Mcp => (!probe.mcp_connected()).then_some("mcp not connected"),
        Transport::Cli => match probe.cli_executable() {
            Some(path) => {
                *cli_executable = Some(path);
                None
            }
            None => Some("ax executable not found"),
        },
        Transport::Rest => {
            let has_host = match probe.rest_host() {
                Some(host) => !host.trim().is_empty(),
                None => false,
            };
            if !has_host {
                Some("no remote host configured")
            } else if !probe.rest_token_present() {
                Some("no remote token configured")
            } else {
                None
            }
        }
        Transport::Spool => (!probe.spool_writable()).then_some("offline spool not writable"),
    }
}

/// The transports for one call of `capability_id`. `writes` is the caller's
/// classification of this call (for a per-action capability, the result of
/// its action classifier). See the module documentation for the rules.
pub fn resolve(
    capability_id: &str,
    writes: bool,
    config: &TransportConfig,
    probe: &dyn Probe,
) -> Result<Resolution, ResolveError> {
    let capability = CAPABILITIES
        .iter()
        .find(|c| c.id == capability_id)
        .ok_or_else(|| ResolveError::Unsupported(capability_id.to_string()))?;
    let mut transports = Vec::new();
    let mut excluded: Vec<Excluded> = Vec::new();
    let mut cli_executable = None;
    let mut seen: Vec<Transport> = Vec::new();
    for &transport in &config.order {
        if seen.contains(&transport) {
            continue;
        }
        seen.push(transport);
        let reason = if !config.allows(transport) {
            Some(Exclusion::Forbidden)
        } else if let Some(why) = unsupported(capability, transport, writes) {
            Some(Exclusion::Unsupported(why))
        } else {
            unavailable(transport, probe, &mut cli_executable).map(Exclusion::Unavailable)
        };
        match reason {
            None => transports.push(transport),
            Some(reason) => excluded.push(Excluded { transport, reason }),
        }
    }
    for transport in Transport::PRIORITY {
        if !seen.contains(&transport) {
            excluded.push(Excluded {
                transport,
                reason: Exclusion::Forbidden,
            });
        }
    }
    if !transports.contains(&Transport::Cli) {
        cli_executable = None;
    }
    Ok(Resolution {
        capability,
        writes,
        transports,
        excluded,
        cli_executable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::load_transports_from;
    use crate::transport::Permissions;
    use crate::transport::Transport::{Cli, Mcp, Rest, Spool};
    use std::cell::RefCell;

    fn everything() -> StaticProbe {
        StaticProbe {
            mcp_connected: true,
            cli_executable: Some(PathBuf::from("/opt/ax/bin/ax")),
            rest_host: Some("https://ax.example.test".into()),
            rest_token_present: true,
            spool_writable: true,
        }
    }

    /// Records which transports were probed.
    struct Recording {
        inner: StaticProbe,
        probed: RefCell<Vec<Transport>>,
    }

    impl Probe for Recording {
        fn mcp_connected(&self) -> bool {
            self.probed.borrow_mut().push(Mcp);
            self.inner.mcp_connected()
        }
        fn cli_executable(&self) -> Option<PathBuf> {
            self.probed.borrow_mut().push(Cli);
            self.inner.cli_executable()
        }
        fn rest_host(&self) -> Option<String> {
            self.probed.borrow_mut().push(Rest);
            self.inner.rest_host()
        }
        fn rest_token_present(&self) -> bool {
            self.inner.rest_token_present()
        }
        fn spool_writable(&self) -> bool {
            self.probed.borrow_mut().push(Spool);
            self.inner.spool_writable()
        }
    }

    fn config(perms: Permissions) -> TransportConfig {
        TransportConfig {
            order: Transport::PRIORITY
                .into_iter()
                .filter(|t| perms.allows(*t))
                .collect(),
            permissions: perms,
        }
    }

    #[test]
    fn an_unknown_capability_is_unsupported() {
        let err = resolve(
            "ax_no_such_tool",
            false,
            &TransportConfig::default(),
            &everything(),
        )
        .unwrap_err();
        assert_eq!(err.error_code(), ErrorCode::Unsupported);
        assert!(err.to_string().starts_with("unsupported"));
    }

    #[test]
    fn a_write_with_a_spool_event_resolves_every_transport() {
        let r = resolve(
            "ax_remember",
            true,
            &TransportConfig::default(),
            &everything(),
        )
        .unwrap();
        // The generic REST route serves every remotely served tool.
        assert_eq!(r.transports, vec![Mcp, Cli, Rest, Spool]);
        assert_eq!(
            r.rest_route().as_deref(),
            Some("/v1/projects/{project}/tools/ax_remember")
        );
        assert_eq!(r.cli_executable, Some(PathBuf::from("/opt/ax/bin/ax")));
        assert_eq!(r.first(), Some(Mcp));
        assert_eq!(r.error_code(), None);
    }

    #[test]
    fn reads_are_never_spooled() {
        let r = resolve(
            "ax_explore",
            false,
            &TransportConfig::default(),
            &everything(),
        )
        .unwrap();
        assert_eq!(r.transports, vec![Mcp, Cli, Rest]);
        assert_eq!(
            r.exclusion(Spool),
            Some(Exclusion::Unsupported("reads are not spooled"))
        );
        // A write the spool has no event for is not spooled either.
        let r = resolve("ax_index", true, &TransportConfig::default(), &everything()).unwrap();
        assert!(!r.transports.contains(&Spool));
    }

    #[test]
    fn rest_needs_a_mapping_a_host_and_a_token() {
        let mut probe = everything();
        let r = resolve(
            "ax_intelligence",
            false,
            &TransportConfig::default(),
            &probe,
        )
        .unwrap();
        assert_eq!(r.transports, vec![Mcp, Cli, Rest]);
        probe.rest_token_present = false;
        let r = resolve(
            "ax_intelligence",
            false,
            &TransportConfig::default(),
            &probe,
        )
        .unwrap();
        assert_eq!(
            r.exclusion(Rest),
            Some(Exclusion::Unavailable("no remote token configured"))
        );
        // ADR-003: without a host REST is unavailable, token or not.
        probe.rest_token_present = true;
        for host in [None, Some(String::new()), Some("  ".to_string())] {
            probe.rest_host = host;
            let r = resolve(
                "ax_intelligence",
                false,
                &TransportConfig::default(),
                &probe,
            )
            .unwrap();
            assert_eq!(
                r.exclusion(Rest),
                Some(Exclusion::Unavailable("no remote host configured"))
            );
            assert_eq!(
                r.exclusion(Rest).unwrap().error_code(),
                ErrorCode::Unavailable
            );
        }
    }

    #[test]
    fn rest_only_when_nothing_local_is_there() {
        let probe = StaticProbe {
            rest_host: Some("https://ax.example.test".into()),
            rest_token_present: true,
            ..StaticProbe::default()
        };
        let r = resolve(
            "ax_intelligence",
            false,
            &TransportConfig::default(),
            &probe,
        )
        .unwrap();
        assert_eq!(r.transports, vec![Rest]);
        assert_eq!(r.cli_executable, None);
    }

    #[test]
    fn a_forbidden_transport_is_never_probed_or_listed() {
        let probe = Recording {
            inner: everything(),
            probed: RefCell::new(Vec::new()),
        };
        let perms = Permissions {
            mcp: false,
            rest: false,
            ..Permissions::default()
        };
        let r = resolve("ax_intelligence", true, &config(perms), &probe).unwrap();
        assert_eq!(r.transports, vec![Cli]);
        assert_eq!(probe.probed.borrow().as_slice(), &[Cli]);
        assert_eq!(r.exclusion(Mcp), Some(Exclusion::Forbidden));
        assert_eq!(r.exclusion(Rest), Some(Exclusion::Forbidden));
        // Even when a hand-built order lists it, permissions win.
        let sneaky = TransportConfig {
            order: Transport::PRIORITY.to_vec(),
            permissions: perms,
        };
        probe.probed.borrow_mut().clear();
        let r = resolve("ax_intelligence", true, &sneaky, &probe).unwrap();
        assert_eq!(r.transports, vec![Cli]);
        assert!(!probe.probed.borrow().contains(&Mcp));
        assert!(!probe.probed.borrow().contains(&Rest));
    }

    #[test]
    fn a_machine_forbidden_transport_stays_out_whatever_the_project_says() {
        let dir = tempfile::tempdir().unwrap();
        let machine = dir.path().join("machine.json");
        let project = dir.path().join("ax.json");
        std::fs::write(&machine, r#"{"transports":{"mcp":false}}"#).unwrap();
        std::fs::write(
            &project,
            r#"{"transports":{"mcp":true,"order":["mcp","cli","rest","offline"]}}"#,
        )
        .unwrap();
        let loaded = load_transports_from(Some(&project), Some(&machine));
        let probe = Recording {
            inner: everything(),
            probed: RefCell::new(Vec::new()),
        };
        let r = resolve("ax_remember", true, &loaded.config, &probe).unwrap();
        assert_eq!(r.transports, vec![Cli, Rest, Spool]);
        assert_eq!(r.exclusion(Mcp), Some(Exclusion::Forbidden));
        assert!(!probe.probed.borrow().contains(&Mcp));
    }

    #[test]
    fn the_configured_order_is_followed() {
        let config = TransportConfig {
            order: vec![Cli, Spool, Mcp],
            permissions: Permissions {
                rest: false,
                ..Permissions::default()
            },
        };
        let r = resolve("ax_remember", true, &config, &everything()).unwrap();
        assert_eq!(r.transports, vec![Cli, Spool, Mcp]);
        assert_eq!(r.exclusion(Rest), Some(Exclusion::Forbidden));
    }

    #[test]
    fn remote_only_tools_have_no_cli() {
        let r = resolve(
            "ax_access",
            true,
            &TransportConfig::default(),
            &everything(),
        )
        .unwrap();
        assert_eq!(r.transports, vec![Mcp, Rest]);
        assert_eq!(
            r.exclusion(Cli),
            Some(Exclusion::Unsupported("no cli mapping"))
        );
        assert_eq!(r.cli_executable, None);
    }

    #[test]
    fn an_empty_resolution_reports_the_honest_code() {
        // Able transports exist but are down: unavailable.
        let r = resolve(
            "ax_remember",
            true,
            &TransportConfig::default(),
            &StaticProbe {
                spool_writable: false,
                ..StaticProbe::default()
            },
        )
        .unwrap();
        assert!(r.transports.is_empty());
        assert_eq!(r.error_code(), Some(ErrorCode::Unavailable));
        // Everything able is forbidden: prohibited.
        let r = resolve(
            "ax_remember",
            true,
            &config(Permissions::NONE),
            &everything(),
        )
        .unwrap();
        assert_eq!(r.error_code(), Some(ErrorCode::Prohibited));
        assert_eq!(r.excluded.len(), 4);
        // A forbidden transport that could carry the call makes it
        // prohibited, even when a permitted one cannot carry it.
        let only_rest = Permissions {
            rest: true,
            ..Permissions::NONE
        };
        let r = resolve("ax_lsp", true, &config(only_rest), &everything()).unwrap();
        assert_eq!(
            r.exclusion(Rest),
            Some(Exclusion::Unsupported(NO_REST_ROUTE))
        );
        assert_eq!(r.error_code(), Some(ErrorCode::Prohibited));
        let only_spool = Permissions {
            spool: true,
            ..Permissions::NONE
        };
        let r = resolve("ax_explore", false, &config(only_spool), &everything()).unwrap();
        assert_eq!(r.error_code(), Some(ErrorCode::Prohibited));
    }

    #[test]
    fn a_stated_rest_exception_is_cited_instead_of_no_mapping() {
        // OD-30 answer 1: the learned-memory actions are served over the
        // generic REST route, so REST carries the tool.
        let r = resolve(
            "ax_learned_memory",
            false,
            &TransportConfig::default(),
            &everything(),
        )
        .unwrap();
        assert_eq!(r.exclusion(Rest), None);
        assert_eq!(r.transports, vec![Mcp, Cli, Rest]);
        assert_eq!(
            r.rest_route().as_deref(),
            Some("/v1/projects/{project}/tools/ax_learned_memory")
        );
        assert_eq!(r.first(), Some(Mcp));
        // Every tool without a REST route cites its exception when it has
        // one, and says it is not served remotely otherwise.
        for cap in CAPABILITIES.iter().filter(|cap| rest_route(cap).is_none()) {
            let r = resolve(cap.id, false, &TransportConfig::default(), &everything()).unwrap();
            let expected = cap.rest_exception.unwrap_or(NO_REST_ROUTE);
            assert_eq!(
                r.exclusion(Rest),
                Some(Exclusion::Unsupported(expected)),
                "{}",
                cap.id
            );
            assert_eq!(r.rest_route(), None, "{}", cap.id);
        }
    }

    #[test]
    fn every_registered_capability_resolves_over_mcp() {
        for cap in CAPABILITIES {
            let r = resolve(cap.id, false, &TransportConfig::default(), &everything()).unwrap();
            assert_eq!(r.first(), Some(Mcp), "{}", cap.id);
            // REST resolves exactly for the tools served remotely or with a
            // dedicated route.
            assert_eq!(
                r.transports.contains(&Rest),
                rest_route(cap).is_some(),
                "{}",
                cap.id
            );
            assert_eq!(
                r.transports.contains(&Rest),
                cap.served_remotely() || cap.rest.is_some(),
                "{}",
                cap.id
            );
        }
        for (id, types) in SPOOL_CAPABILITIES {
            assert!(ax_capability::get(id).is_some(), "{id} is not registered");
            assert!(!types.is_empty());
        }
    }
}

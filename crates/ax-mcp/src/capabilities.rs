//! Discovery: the `ax_capabilities` tool and `ax capabilities`
//! (AX-SPEC-INTELLIGENCE-001 P12.B and P12.C, plan decision 5), and the
//! generated parity matrix of `ax instructions --parity` (decision 6).
//!
//! Everything is generated from the capability registry
//! (`ax_remote_client::capability`): per capability and per action its
//! version, remote permission tier and client scope, idempotency, error
//! codes ([`Capability::all_errors`]), the mapping or stated exception per
//! transport (MCP, CLI native or `ax tool`, REST [`Capability::rest_route`]),
//! and its state in this build and configuration ([`State`]). The resolved
//! transport order of each capability comes from the P04 resolver
//! ([`ax_offline::resolve`]); per owner decision OD-30 answer 4 discovery
//! only reports it and agents switch transports themselves. The 15
//! operations of spec section 3 ([`PARITY_OPERATIONS`]) and the deferred
//! operations ([`DEFERRED_OPERATIONS`]) are part of every answer, and so
//! are the deferred AX Admin sections ([`DEFERRED_SECTIONS`], under
//! `deferredSections`; P13 plan decision 3, an additive field).
//!
//! A capability the local stdio MCP server does not serve by a stated
//! exception (`ax_admin`, [`capability::ADMIN_LOCAL_MCP_EXCEPTION`]) is
//! `unavailable` on the local MCP surface with that exception as its
//! reason; its MCP mapping is the remote MCP route.
//!
//! What the environment holds is gathered once in [`Facts::gather`]
//! (configuration files only; no network, no process, no keyring) and the
//! answer is a pure function of it ([`build`]), so tests pass their own
//! facts. The answer carries no local path: an executable path is only
//! probed for presence, transport warnings name files the way `ax_status`
//! does ([`crate::tools::transport_warnings_shown`]).
//!
//! Bounded: without a filter every capability gets one summary row (state,
//! tier, scope, idempotency, the state per transport, the resolved order
//! and its action names with their states); `capability` or `operation`
//! returns full rows (error codes, the mapping per transport, the
//! resolver's exclusions and every action in full). The size depends on the
//! registry only, never on project data.

use std::path::Path;

use ax_offline::{StaticProbe, Transport, TransportConfig};
use ax_remote_client::capability::{
    self, ActionSpec, ActionWrites, Capability, ClientScope, DeferredOperation, DeferredSection,
    Discovery, ParityBinding, ParityMapping, ParityOperation, ParityTransport, RemoteGrant,
    RemoteTier, UnsupportedOperation, CAPABILITIES, COMMON_ERRORS, DEFERRED_OPERATIONS,
    DEFERRED_SECTIONS, PARITY_OPERATIONS, UNSUPPORTED_OPERATIONS,
};
use serde_json::{json, Map, Value};

/// The deferred operation named by CLI words after `ax`, and the
/// `unsupported` message of any operation that is not built (deferred or
/// unsupported, P12-SV-F02) named by them: the CLI answers it `unsupported`
/// (exit 3) before clap would call it a usage error (P12-R06 F2).
pub use ax_remote_client::capability::{deferred_by_cli, refused_by_cli};

/// The version of the shape of a discovery answer.
pub const DISCOVERY_VERSION: u32 = 1;

/// Every state a capability, action or transport can be in, in this order.
pub const STATES: [&str; 6] = [
    "available",
    "disabled",
    "unsupported",
    "deferred",
    "unavailable",
    "prohibited",
];

/// Why learned memory is off (the P06 gate).
pub const LEARNED_MEMORY_OFF: &str = "learned memory is off: enable memoryProviders and memoryProviders.providers.learned in ~/.ax/config.json";

/// Why training is off when the gate gave no reason.
const TRAINING_OFF: &str = "training is off: set learnedMemory.training.enabled to true and configure learnedMemory.training.trainer.command in ~/.ax/config.json";

/// Why `ax_intelligence` is off at run time.
const INTELLIGENCE_OFF: &str =
    "AX Intelligence is off: set intelligence.enabled to true in ~/.ax/config.json";

/// Why `ax_offline` `sync` is off.
const OFFLINE_SYNC_OFF: &str = "offline import is disabled in ax.json (offline.enabled)";

/// Why a capability that the local stdio MCP server does not serve is
/// unavailable there, when none of its actions states the exception.
const NOT_ON_LOCAL_MCP: &str = "not served by the local stdio MCP server: call it over the remote MCP route, REST or its native CLI command";

/// The `ax_learned_memory` actions that answer while learned memory is off.
const LEARNED_MEMORY_ALWAYS: &[&str] = &["status", "hardware"];

/// The resolver's reasons for an unavailable transport
/// (`ax_offline::resolve`), repeated so a transport state reads the same.
const MCP_NOT_CONNECTED: &str = "mcp not connected";
const NO_EXECUTABLE: &str = "ax executable not found";
const NO_REMOTE_HOST: &str = "no remote host configured";
const NO_REMOTE_TOKEN: &str = "no remote token configured";
const FORBIDDEN: &str = "forbidden by the transport configuration";

/// The state of a capability, action or transport in this build and
/// configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// It can be called now.
    Available,
    /// It exists but is switched off by configuration.
    Disabled(String),
    /// This build or transport does not have it.
    Unsupported(String),
    /// Planned in a later step ([`DEFERRED_OPERATIONS`]).
    Deferred(String),
    /// It exists but cannot be reached from here now.
    Unavailable(String),
    /// The configuration forbids it.
    Prohibited(String),
}

impl State {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Disabled(_) => "disabled",
            Self::Unsupported(_) => "unsupported",
            Self::Deferred(_) => "deferred",
            Self::Unavailable(_) => "unavailable",
            Self::Prohibited(_) => "prohibited",
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Available => None,
            Self::Disabled(reason)
            | Self::Unsupported(reason)
            | Self::Deferred(reason)
            | Self::Unavailable(reason)
            | Self::Prohibited(reason) => Some(reason),
        }
    }

    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }

    /// `state`, and `reason` when there is one.
    fn write(&self, row: &mut Map<String, Value>) {
        row.insert("state".into(), json!(self.as_str()));
        if let Some(reason) = self.reason() {
            row.insert("reason".into(), json!(reason));
        }
    }
}

/// Where the discovery call came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// The local MCP server (stdio).
    Mcp,
    /// `ax capabilities` in a shell.
    Cli,
    /// A remote host (the remote MCP route or REST).
    Remote,
}

impl Surface {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mcp => "mcp",
            Self::Cli => "cli",
            Self::Remote => "remote",
        }
    }
}

/// What the environment holds, read once per call.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub surface: Surface,
    /// The P06 learned-memory gate.
    pub learned_memory_enabled: bool,
    /// The P08 training gate (learned memory, training, a trainer).
    pub training_enabled: bool,
    /// Why training is off, when it is.
    pub training_off_reason: Option<String>,
    /// `None`: this build has no `intelligence` feature.
    pub intelligence_enabled: Option<bool>,
    /// A manual offline import may run (`offline.enabled`).
    pub offline_sync_enabled: bool,
    /// The effective `transports` configuration (P04, ADR-007).
    pub transports: TransportConfig,
    /// What was noticed reading it, with file names as `ax_status` shows them.
    pub transport_warnings: Vec<String>,
    /// The resolver's view of the environment. Only presence is reported.
    pub probe: StaticProbe,
}

impl Facts {
    /// Read the configuration of the project at `root` and the machine.
    pub fn gather(root: &Path, surface: Surface) -> Facts {
        let gate = ax_training::config::current_training_gate(root);
        let loaded = ax_offline::config::load_transports(root);
        // A remote caller gets only facts that hold for it (P12-SV-F05): the
        // order and the forbidden transports, which the host enforces
        // (OD-31), but not what the host noticed reading its own
        // configuration files, which the caller can neither see nor fix.
        let transport_warnings = if surface == Surface::Remote {
            Vec::new()
        } else {
            crate::tools::transport_warnings_shown(root, &loaded.warnings)
        };
        Facts {
            surface,
            learned_memory_enabled: gate.learned_memory_enabled,
            training_enabled: gate.enabled,
            training_off_reason: gate.reason().map(str::to_string),
            intelligence_enabled: intelligence_enabled(root),
            offline_sync_enabled: ax_offline::config::load(root)
                .config
                .trigger_allowed(ax_offline::Trigger::Manual),
            transports: loaded.config,
            transport_warnings,
            probe: probe_for(surface),
        }
    }

    /// The defaults of a fresh machine: learned memory, training and
    /// intelligence off, offline import on, every transport permitted in
    /// the default order, an `ax` executable, no remote host. The MCP
    /// connection follows the surface. For tests and examples.
    pub fn defaults(surface: Surface) -> Facts {
        Facts {
            surface,
            learned_memory_enabled: false,
            training_enabled: false,
            training_off_reason: Some(LEARNED_MEMORY_OFF.to_string()),
            intelligence_enabled: built_feature("intelligence").then_some(false),
            offline_sync_enabled: true,
            transports: TransportConfig::default(),
            transport_warnings: Vec::new(),
            probe: StaticProbe {
                mcp_connected: surface != Surface::Cli,
                cli_executable: Some(std::path::PathBuf::from("ax")),
                ..StaticProbe::default()
            },
        }
    }
}

#[cfg(feature = "intelligence")]
fn intelligence_enabled(root: &Path) -> Option<bool> {
    let user = ax_offline::config::user_config_path();
    Some(
        ax_intelligence::config::load(user.as_deref(), root)
            .config
            .enabled,
    )
}

#[cfg(not(feature = "intelligence"))]
fn intelligence_enabled(_root: &Path) -> Option<bool> {
    None
}

/// The probe of one surface. A remote caller reaches this host over MCP
/// and REST, never its CLI; a local caller has this executable and, when
/// one is stored, a remote sign-in.
fn probe_for(surface: Surface) -> StaticProbe {
    match surface {
        Surface::Remote => StaticProbe {
            mcp_connected: true,
            cli_executable: None,
            rest_host: Some("this host".into()),
            rest_token_present: true,
            ..StaticProbe::default()
        },
        Surface::Mcp | Surface::Cli => {
            let (rest_host, rest_token_present) = stored_remote_sign_in();
            StaticProbe {
                mcp_connected: surface == Surface::Mcp,
                cli_executable: std::env::current_exe().ok(),
                rest_host,
                rest_token_present,
                ..StaticProbe::default()
            }
        }
    }
}

/// The first remote host this machine signed in to, from the connection
/// metadata (`~/.ax/remote-connections.json`). Reads the file only: the
/// tokens stay in the OS credential store and are not touched, so a stored
/// entry counts as a token.
fn stored_remote_sign_in() -> (Option<String>, bool) {
    let Ok(path) = ax_remote_client::credentials::metadata_path() else {
        return (None, false);
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return (None, false);
    };
    let list: Vec<ax_remote_client::credentials::Connection> =
        serde_json::from_str(&text).unwrap_or_default();
    match list.into_iter().next() {
        Some(connection) => (Some(connection.url), true),
        None => (None, false),
    }
}

/// Whether a Cargo feature the registry names is built in. Each arm is a
/// `cfg!` constant; the match keeps one line per feature.
#[allow(clippy::match_like_matches_macro)]
fn built_feature(feature: &str) -> bool {
    match feature {
        "intelligence" => cfg!(feature = "intelligence"),
        "replication" => cfg!(feature = "replication"),
        "orchestration" => cfg!(feature = "orchestration"),
        _ => false,
    }
}

/// The features the registry names, in registry order, once each.
fn registry_features() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for feature in CAPABILITIES.iter().filter_map(|c| c.feature) {
        if !out.contains(&feature) {
            out.push(feature);
        }
    }
    out
}

/// What to return.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// A tool id: only that capability, in full.
    pub capability: Option<String>,
    /// A parity operation id, an action of `capability`, or a deferred
    /// action name.
    pub operation: Option<String>,
}

// ---- states ----

/// The stated exception of a capability that is served remotely and by the
/// CLI but not by the local stdio MCP server (`!cli.tool` without being
/// remote-only, P13-R01): the first action's exception, else
/// [`NOT_ON_LOCAL_MCP`]. `None` for every other capability.
fn local_mcp_exception(cap: &Capability) -> Option<&'static str> {
    if cap.cli.tool
        || matches!(
            cap.remote,
            RemoteTier::RemoteOnly(_) | RemoteTier::NotRemote
        )
    {
        return None;
    }
    Some(
        cap.actions
            .iter()
            .find_map(|action| action.exception)
            .unwrap_or(NOT_ON_LOCAL_MCP),
    )
}

/// The state of `cap` for `facts`.
pub fn capability_state(cap: &Capability, facts: &Facts) -> State {
    if let Some(feature) = cap.feature {
        if !built_feature(feature) {
            return State::Unsupported(format!(
                "not in this build: it needs the `{feature}` Cargo feature"
            ));
        }
    }
    match (cap.remote, facts.surface) {
        (RemoteTier::RemoteOnly(_), Surface::Mcp | Surface::Cli) => {
            return State::Unavailable(
                "served by a remote host only (`ax mcp remote serve`): call it over the remote MCP route or REST"
                    .into(),
            );
        }
        (RemoteTier::NotRemote, Surface::Remote) => {
            return State::Unavailable(
                "not served by a remote host: use MCP or the CLI on the project's machine".into(),
            );
        }
        (_, Surface::Mcp) => {
            if let Some(exception) = local_mcp_exception(cap) {
                return State::Unavailable(exception.into());
            }
        }
        _ => {}
    }
    match cap.id {
        "ax_intelligence" if facts.intelligence_enabled == Some(false) => {
            State::Disabled(INTELLIGENCE_OFF.into())
        }
        "ax_learned_memory" if !facts.learned_memory_enabled => State::Disabled(format!(
            "{LEARNED_MEMORY_OFF}; only status and hardware answer"
        )),
        _ => State::Available,
    }
}

/// The state of one action of `cap` for `facts`.
pub fn action_state(cap: &Capability, action: &ActionSpec, facts: &Facts) -> State {
    let base = capability_state(cap, facts);
    if matches!(base, State::Unsupported(_) | State::Unavailable(_)) {
        return base;
    }
    if facts.surface == Surface::Remote && action.remote == RemoteGrant::NotRemote {
        return State::Unavailable("not served by a remote host".into());
    }
    match (cap.id, action.name) {
        ("ax_learned_memory", name) => {
            if !facts.learned_memory_enabled {
                if LEARNED_MEMORY_ALWAYS.contains(&name) {
                    State::Available
                } else {
                    State::Disabled(LEARNED_MEMORY_OFF.into())
                }
            } else if name == "train" && !facts.training_enabled {
                State::Disabled(
                    facts
                        .training_off_reason
                        .clone()
                        .unwrap_or_else(|| TRAINING_OFF.into()),
                )
            } else {
                State::Available
            }
        }
        ("ax_offline", "sync") if base.is_available() && !facts.offline_sync_enabled => {
            State::Disabled(OFFLINE_SYNC_OFF.into())
        }
        _ => base,
    }
}

/// The resolver's transport of a parity transport.
fn transport_of(transport: ParityTransport) -> Transport {
    match transport {
        ParityTransport::Mcp => Transport::Mcp,
        ParityTransport::Cli => Transport::Cli,
        ParityTransport::Rest => Transport::Rest,
    }
}

/// Whether `transport` can carry a call now, given that it has a mapping
/// (`mapped` is `Err(why)` when it has none). The configuration is checked
/// first, as the resolver does (threat T7: a forbidden transport is never
/// offered).
fn transport_state(transport: Transport, mapped: Result<(), String>, facts: &Facts) -> State {
    if !facts.transports.allows(transport) {
        return State::Prohibited(FORBIDDEN.into());
    }
    if let Err(why) = mapped {
        return State::Unsupported(why);
    }
    let probe = &facts.probe;
    let unavailable = match transport {
        Transport::Mcp => (!probe.mcp_connected).then_some(MCP_NOT_CONNECTED),
        Transport::Cli => probe.cli_executable.is_none().then_some(NO_EXECUTABLE),
        Transport::Rest => {
            let has_host = probe
                .rest_host
                .as_deref()
                .is_some_and(|host| !host.trim().is_empty());
            if !has_host {
                Some(NO_REMOTE_HOST)
            } else if !probe.rest_token_present {
                Some(NO_REMOTE_TOKEN)
            } else {
                None
            }
        }
        Transport::Spool => (!probe.spool_writable).then_some("offline spool not writable"),
    };
    match unavailable {
        Some(why) => State::Unavailable(why.into()),
        None => State::Available,
    }
}

/// The state of a mapping: the capability's (or action's) own state when
/// it is not available, else the transport's.
/// Without a mapping the transport's answer stands whatever the capability's
/// state is.
fn mapping_state(
    own: State,
    transport: Transport,
    mapped: Result<(), String>,
    facts: &Facts,
) -> State {
    if own.is_available() || mapped.is_err() {
        transport_state(transport, mapped, facts)
    } else {
        own
    }
}

// ---- names ----

fn tier_name(tier: RemoteTier) -> String {
    match tier {
        RemoteTier::Context => "context".into(),
        RemoteTier::Write => "write".into(),
        RemoteTier::ContextGated => "context_gated".into(),
        RemoteTier::Admin => "admin".into(),
        RemoteTier::AdminMutating => "admin_mutating".into(),
        RemoteTier::RemoteOnly(gate) => format!("remote_only:{gate}"),
        RemoteTier::NotRemote => "not_remote".into(),
    }
}

fn scope_value(scope: ClientScope) -> Value {
    match scope {
        ClientScope::Fixed(scope) => json!(scope),
        ClientScope::PerAction { read, write } => json!({ "read": read, "write": write }),
        ClientScope::AdminGrant => json!({
            "admin_grant": true,
            "client_precheck": capability::ADMIN_GRANT_CLIENT_PRECHECK,
        }),
        ClientScope::OwnGate => json!("own_gate"),
        ClientScope::NotRemote => Value::Null,
    }
}

fn writes_name(writes: ActionWrites) -> String {
    match writes {
        ActionWrites::Never => "never".into(),
        ActionWrites::Always => "always".into(),
        ActionWrites::ChatState => "chat_state".into(),
        ActionWrites::PerAction(classifier) => format!("per_action:{classifier}"),
    }
}

fn discovery_name(discovery: Discovery) -> &'static str {
    match discovery {
        Discovery::Core => "core",
        Discovery::GatedByDesign => "gated_by_design",
        Discovery::Unlisted => "unlisted",
    }
}

/// The `ax tool` invocation of a capability, optionally with an action.
fn tool_invocation(id: &str, action: Option<&str>) -> String {
    match action {
        Some(action) => format!("ax tool {id} --args '{{\"action\":\"{action}\"}}'"),
        None => format!("ax tool {id}"),
    }
}

/// The REST methods of a capability's route: the dedicated mapping's, else
/// the generic route's (`POST`; `GET` too where a call may only read).
fn rest_methods(cap: &Capability) -> Vec<&'static str> {
    match cap.rest {
        Some(rest) => rest.methods.to_vec(),
        None => match cap.action_writes {
            ActionWrites::Never | ActionWrites::PerAction(_) => vec!["GET", "POST"],
            ActionWrites::Always | ActionWrites::ChatState => vec!["POST"],
        },
    }
}

// ---- per transport ----

/// The mapping of a whole capability on one transport: `Ok(fields)` or
/// `Err(why there is none)`.
fn capability_mapping(
    cap: &Capability,
    transport: ParityTransport,
) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    match transport {
        ParityTransport::Mcp => {
            out.insert("tool".into(), json!(cap.id));
            if matches!(cap.remote, RemoteTier::RemoteOnly(_)) || local_mcp_exception(cap).is_some()
            {
                out.insert("route".into(), json!("POST /projects/{project}/mcp"));
            }
        }
        ParityTransport::Cli => {
            if !cap.cli.tool && cap.cli.native.is_none() {
                return Err("no cli mapping: served by a remote host only".into());
            }
            if let Some(native) = cap.cli.native {
                out.insert("command".into(), json!(format!("ax {native}")));
            }
            if cap.cli.tool {
                out.insert("tool".into(), json!(tool_invocation(cap.id, None)));
            }
        }
        ParityTransport::Rest => match cap.rest_route() {
            Some(route) => {
                out.insert("route".into(), json!(route));
                out.insert("methods".into(), json!(rest_methods(cap)));
            }
            None => {
                return Err(cap
                    .rest_exception
                    .unwrap_or("not served by a remote host, so not over REST")
                    .to_string())
            }
        },
    }
    Ok(out)
}

/// The mapping of one action on one transport.
fn action_mapping(
    cap: &Capability,
    action: &ActionSpec,
    transport: ParityTransport,
) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    match transport {
        ParityTransport::Mcp => {
            if !action.mcp {
                return Err("the MCP schema does not list this action".into());
            }
            out.insert("tool".into(), json!(cap.id));
            out.insert("action".into(), json!(action.name));
        }
        ParityTransport::Cli => {
            if action.cli.is_none() && !cap.cli.tool {
                return Err("no cli mapping".into());
            }
            if let Some(words) = action.cli {
                out.insert("command".into(), json!(format!("ax {words}")));
            }
            if cap.cli.tool {
                out.insert(
                    "tool".into(),
                    json!(tool_invocation(cap.id, Some(action.name))),
                );
            }
        }
        ParityTransport::Rest => {
            if action.remote == RemoteGrant::NotRemote {
                return Err("not served by a remote host, so not over REST".into());
            }
            let Some(route) = cap.rest_route() else {
                return Err("not served by a remote host, so not over REST".into());
            };
            out.insert("route".into(), json!(route));
            out.insert("action".into(), json!(action.name));
            let methods: &[&str] = if action.writes_state() {
                &["POST"]
            } else {
                &["GET", "POST"]
            };
            out.insert("methods".into(), json!(methods));
        }
    }
    Ok(out)
}

/// One transport entry: the state, its reason, and the mapping fields.
fn transport_entry(
    own: &State,
    transport: ParityTransport,
    mapping: Result<Map<String, Value>, String>,
    facts: &Facts,
) -> (State, Value) {
    let (mapped, mut fields) = match mapping {
        Ok(fields) => (Ok(()), fields),
        Err(why) => (Err(why), Map::new()),
    };
    let state = mapping_state(own.clone(), transport_of(transport), mapped, facts);
    let mut entry = Map::new();
    state.write(&mut entry);
    entry.append(&mut fields);
    (state, Value::Object(entry))
}

/// The P04 resolver's answer for one call: the transports in order, and in
/// full the ones it left out with why.
fn resolution(id: &str, writes: bool, facts: &Facts) -> (Vec<&'static str>, Vec<Value>) {
    match ax_offline::resolve(id, writes, &facts.transports, &facts.probe) {
        Ok(found) => (
            found.transports.iter().map(|t| t.as_str()).collect(),
            found
                .excluded
                .iter()
                .map(|e| {
                    json!({
                        "transport": e.transport.as_str(),
                        "state": e.reason.as_str(),
                        "reason": e.reason.reason(),
                        "code": e.reason.error_code().as_str(),
                    })
                })
                .collect(),
        ),
        Err(error) => (
            Vec::new(),
            vec![json!({ "state": "unsupported", "reason": error.to_string() })],
        ),
    }
}

// ---- rows ----

fn action_row(cap: &Capability, action: &ActionSpec, facts: &Facts, detail: bool) -> Value {
    let state = action_state(cap, action, facts);
    let mut row = Map::new();
    row.insert("name".into(), json!(action.name));
    state.write(&mut row);
    if !detail {
        return Value::Object(row);
    }
    row.insert("writes".into(), json!(writes_name(action.writes)));
    row.insert("grant".into(), json!(action.remote.as_str()));
    row.insert("idempotent".into(), json!(action.idempotent));
    if let Some(exception) = action.exception {
        row.insert("exception".into(), json!(exception));
    }
    let mut transports = Map::new();
    for transport in ParityTransport::ALL {
        let (_, entry) = transport_entry(
            &state,
            transport,
            action_mapping(cap, action, transport),
            facts,
        );
        transports.insert(transport.as_str().into(), entry);
    }
    row.insert("transports".into(), Value::Object(transports));
    let (order, _) = resolution(cap.id, action.writes_state(), facts);
    row.insert("resolvedOrder".into(), json!(order));
    Value::Object(row)
}

fn capability_row(
    cap: &Capability,
    facts: &Facts,
    detail: bool,
    only_action: Option<&str>,
) -> Value {
    let state = capability_state(cap, facts);
    let mut row = Map::new();
    row.insert("id".into(), json!(cap.id));
    row.insert("version".into(), json!(cap.version));
    state.write(&mut row);
    row.insert("tier".into(), json!(tier_name(cap.remote)));
    row.insert("scope".into(), scope_value(cap.client_scope));
    row.insert("idempotent".into(), json!(cap.idempotent));
    if detail {
        row.insert("discovery".into(), json!(discovery_name(cap.discovery)));
        row.insert("writes".into(), json!(writes_name(cap.action_writes)));
        if let Some(feature) = cap.feature {
            row.insert("feature".into(), json!(feature));
        }
        // OD-40: actions that need the admin grant remotely although the
        // tool's tier does not (`ax_answer` `backend` and `test`).
        if !cap.remote_admin_actions.is_empty() {
            row.insert("adminActions".into(), json!(cap.remote_admin_actions));
        }
        row.insert(
            "errors".into(),
            json!(cap
                .all_errors()
                .iter()
                .map(|code| code.as_str())
                .collect::<Vec<_>>()),
        );
    }
    let mut transports = Map::new();
    for transport in ParityTransport::ALL {
        let (on_transport, entry) =
            transport_entry(&state, transport, capability_mapping(cap, transport), facts);
        let value = if detail {
            entry
        } else {
            json!(on_transport.as_str())
        };
        transports.insert(transport.as_str().into(), value);
    }
    row.insert("transports".into(), Value::Object(transports));
    let writes = !matches!(cap.action_writes, ActionWrites::Never);
    let (order, excluded) = resolution(cap.id, writes, facts);
    row.insert("resolvedOrder".into(), json!(order));
    if detail {
        row.insert("excluded".into(), json!(excluded));
    }
    if !cap.actions.is_empty() {
        let actions: Vec<Value> = cap
            .actions
            .iter()
            .filter(|a| only_action.is_none_or(|name| a.name == name))
            .map(|a| action_row(cap, a, facts, detail))
            .collect();
        row.insert("actions".into(), json!(actions));
    }
    Value::Object(row)
}

// ---- parity ----

/// The text of one parity mapping on one transport: the MCP tool (and
/// action), the native CLI command or `ax tool`, the REST route (and
/// action). `None` when the transport has no mapping for it.
pub fn parity_mapping_text(mapping: &ParityMapping, transport: ParityTransport) -> Option<String> {
    let cap = capability::get(mapping.capability)?;
    match transport {
        ParityTransport::Mcp => Some(match mapping.action {
            Some(action) => format!("{} action={action}", cap.id),
            None => cap.id.to_string(),
        }),
        ParityTransport::Cli => {
            let native = match mapping.action {
                Some(action) => cap.action(action).and_then(|a| a.cli),
                None => cap.cli.native,
            };
            match native {
                Some(words) => Some(format!("ax {words}")),
                None if cap.cli.tool => Some(tool_invocation(cap.id, mapping.action)),
                None => None,
            }
        }
        ParityTransport::Rest => cap.rest_route().map(|route| match mapping.action {
            Some(action) => format!("POST {route} with {}", rest_action_body(action)),
            None => route,
        }),
    }
}

/// The JSON body that names `action` on a REST route: an argument of the
/// call, never part of the path (P12-SV-F01).
fn rest_action_body(action: &str) -> String {
    json!({ "action": action }).to_string()
}

/// The state of one parity mapping on one transport.
fn parity_mapping_state(
    mapping: &ParityMapping,
    transport: ParityTransport,
    facts: &Facts,
) -> State {
    let Some(cap) = capability::get(mapping.capability) else {
        return State::Unsupported(format!("`{}` is not in the registry", mapping.capability));
    };
    let own = match mapping.action.and_then(|name| cap.action(name)) {
        Some(action) => action_state(cap, action, facts),
        None => capability_state(cap, facts),
    };
    let mapped = match parity_mapping_text(mapping, transport) {
        Some(_) => Ok(()),
        None => Err(format!("no {} mapping", transport.as_str())),
    };
    mapping_state(own, transport_of(transport), mapped, facts)
}

fn binding_value(
    binding: ParityBinding,
    transport: ParityTransport,
    facts: Option<&Facts>,
) -> Value {
    match binding {
        ParityBinding::Mapped(mappings) => {
            let rows: Vec<Value> = mappings
                .iter()
                .map(|m| {
                    let mut row = Map::new();
                    row.insert("capability".into(), json!(m.capability));
                    if let Some(action) = m.action {
                        row.insert("action".into(), json!(action));
                    }
                    row.insert("mapping".into(), json!(parity_mapping_text(m, transport)));
                    if let Some(facts) = facts {
                        parity_mapping_state(m, transport, facts).write(&mut row);
                    }
                    Value::Object(row)
                })
                .collect();
            json!({ "kind": "mapping", "mappings": rows })
        }
        ParityBinding::Command(words) => {
            let commands: Vec<String> = words.iter().map(|w| format!("ax {w}")).collect();
            let mut row = json!({ "kind": "command", "commands": commands });
            if let Some(facts) = facts {
                let state = transport_state(transport_of(transport), Ok(()), facts);
                let mut fields = Map::new();
                state.write(&mut fields);
                if let Some(object) = row.as_object_mut() {
                    object.append(&mut fields);
                }
            }
            row
        }
        ParityBinding::Exception { reason } => json!({ "kind": "exception", "reason": reason }),
    }
}

fn parity_value(op: &ParityOperation, facts: Option<&Facts>) -> Value {
    let mut row = Map::new();
    row.insert("id".into(), json!(op.id));
    row.insert("title".into(), json!(op.title));
    for transport in ParityTransport::ALL {
        row.insert(
            transport.as_str().into(),
            binding_value(op.binding(transport), transport, facts),
        );
    }
    Value::Object(row)
}

/// The parity matrix: every operation of [`PARITY_OPERATIONS`] × MCP, CLI
/// and REST, each a mapping, a CLI command or a stated exception. Pure
/// registry data, the same in every build and configuration (the golden
/// of `ax instructions --parity --json`).
pub fn parity_matrix() -> Vec<Value> {
    PARITY_OPERATIONS
        .iter()
        .map(|op| parity_value(op, None))
        .collect()
}

/// One parity mapping as Markdown: the request in backticks, and on REST
/// the body that names the action in its own backticks.
fn markdown_mapping(mapping: &ParityMapping, transport: ParityTransport) -> String {
    let rest_action = match (transport, mapping.action) {
        (ParityTransport::Rest, Some(action)) => Some(action),
        _ => None,
    };
    let route = capability::get(mapping.capability).and_then(Capability::rest_route);
    match (rest_action, route) {
        (Some(action), Some(route)) => {
            format!("`POST {route}` with `{}`", rest_action_body(action))
        }
        _ => match parity_mapping_text(mapping, transport) {
            Some(text) => format!("`{text}`"),
            None => format!("unsupported (`{}`)", mapping.capability),
        },
    }
}

fn markdown_cell(binding: ParityBinding, transport: ParityTransport) -> String {
    let text = match binding {
        ParityBinding::Mapped(mappings) => mappings
            .iter()
            .map(|m| markdown_mapping(m, transport))
            .collect::<Vec<_>>()
            .join("<br>"),
        ParityBinding::Command(words) => words
            .iter()
            .map(|w| format!("`ax {w}`"))
            .collect::<Vec<_>>()
            .join("<br>"),
        ParityBinding::Exception { reason } => format!("exception: {reason}"),
    };
    text.replace('|', "\\|")
}

/// [`parity_matrix`] as a Markdown table (`ax instructions --parity`).
pub fn parity_markdown() -> String {
    let mut out = String::from(
        "# ax parity matrix\n\nThe operations of AX-SPEC-INTELLIGENCE-001 section 3 on MCP, the CLI and REST: \
         the mapping, or the stated exception. Generated from the capability registry. \
         `{project}` is the project id on the remote host.\n\n\
         | Operation | MCP | CLI | REST |\n|---|---|---|---|\n",
    );
    for op in PARITY_OPERATIONS {
        out.push_str(&format!(
            "| {} (`{}`) | {} | {} | {} |\n",
            op.title,
            op.id,
            markdown_cell(op.mcp, ParityTransport::Mcp),
            markdown_cell(op.cli, ParityTransport::Cli),
            markdown_cell(op.rest, ParityTransport::Rest),
        ));
    }
    out.push_str("\nDeferred operations (not built; a call answers `unsupported`):\n\n");
    for d in DEFERRED_OPERATIONS {
        out.push_str(&format!(
            "- `{}` action `{}` (proposed CLI words after ax: {}): {}, {}\n",
            d.capability, d.action, d.proposed_cli, d.step, d.reason
        ));
    }
    out.push_str(
        "\nUnsupported operations (not built and not planned; a call answers `unsupported`):\n\n",
    );
    for u in UNSUPPORTED_OPERATIONS {
        out.push_str(&format!(
            "- `{}` action `{}` (proposed CLI words after ax: {}): {}\n",
            u.capability, u.action, u.proposed_cli, u.reason
        ));
    }
    out
}

/// One deferred operation. `proposedCli` is the words spec section 6.4
/// proposes after `ax`; no such command exists.
fn deferred_value(d: &DeferredOperation) -> Value {
    json!({
        "capability": d.capability,
        "action": d.action,
        "proposedCli": d.proposed_cli,
        "step": d.step,
        "state": "deferred",
        "reason": d.reason,
        "error": capability::deferred::DEFERRED_ERROR.as_str(),
        "message": d.message(),
    })
}

/// Every deferred operation ([`DEFERRED_OPERATIONS`]) with its step, reason
/// and the `unsupported` message a call of it answers.
pub fn deferred_operations() -> Vec<Value> {
    DEFERRED_OPERATIONS.iter().map(deferred_value).collect()
}

/// One unsupported operation (P12-SV-F02): not built and not planned.
/// `proposedCli` is the words spec section 6.4 proposes after `ax`; no
/// such command exists.
fn unsupported_value(u: &UnsupportedOperation) -> Value {
    json!({
        "capability": u.capability,
        "action": u.action,
        "proposedCli": u.proposed_cli,
        "state": "unsupported",
        "reason": u.reason,
        "error": capability::deferred::DEFERRED_ERROR.as_str(),
        "message": u.message(),
    })
}

/// One deferred AX Admin section: no page, no action, no CLI word, no
/// route. `operations` names the deferred operations it would drive.
fn deferred_section_value(s: &DeferredSection) -> Value {
    json!({
        "id": s.id,
        "title": s.title,
        "step": s.step,
        "state": "deferred",
        "reason": s.reason,
        "operations": s.operations,
        "message": s.message(),
    })
}

/// Every deferred AX Admin section ([`DEFERRED_SECTIONS`]), in admin order.
/// AX Admin draws its deferred rows from this list only.
pub fn deferred_sections() -> Vec<Value> {
    DEFERRED_SECTIONS
        .iter()
        .map(deferred_section_value)
        .collect()
}

/// Every unsupported operation ([`UNSUPPORTED_OPERATIONS`]) with its reason
/// and the `unsupported` message a call of it answers.
pub fn unsupported_operations() -> Vec<Value> {
    UNSUPPORTED_OPERATIONS
        .iter()
        .map(unsupported_value)
        .collect()
}

/// Whether a parity operation maps `capability` (and, when given, that
/// action or the whole tool) on any transport.
fn parity_mentions(op: &ParityOperation, capability: &str, action: Option<&str>) -> bool {
    ParityTransport::ALL.iter().any(|t| {
        op.binding(*t).mappings().iter().any(|m| {
            m.capability == capability
                && match (action, m.action) {
                    (Some(wanted), Some(mapped)) => wanted == mapped,
                    _ => true,
                }
        })
    })
}

/// The capabilities a parity operation maps, in order, once each.
fn parity_capabilities(op: &ParityOperation) -> Vec<&'static Capability> {
    let mut out: Vec<&'static Capability> = Vec::new();
    for transport in ParityTransport::ALL {
        for m in op.binding(transport).mappings() {
            if let Some(cap) = capability::get(m.capability) {
                if !out.iter().any(|c| c.id == cap.id) {
                    out.push(cap);
                }
            }
        }
    }
    out
}

// ---- the answer ----

/// The discovery answer for `facts` and `filter`. An unknown capability or
/// operation is an argument error (`invalid ...`, taxonomy `invalid`).
pub fn build(facts: &Facts, filter: &Filter) -> Result<Value, String> {
    let wanted = match filter.capability.as_deref() {
        None => None,
        Some(id) => Some(capability::get(id).ok_or_else(|| {
            format!(
                "invalid capability `{id}`: not in the registry; call without a filter for the list"
            )
        })?),
    };
    let mut caps: Vec<(&'static Capability, Option<&str>)> = Vec::new();
    let parity: Vec<&'static ParityOperation>;
    let deferred: Vec<&'static DeferredOperation>;
    let mut unsupported: Vec<&'static UnsupportedOperation> = Vec::new();
    match (wanted, filter.operation.as_deref()) {
        (None, None) => {
            caps = CAPABILITIES.iter().map(|c| (c, None)).collect();
            parity = PARITY_OPERATIONS.iter().collect();
            deferred = DEFERRED_OPERATIONS.iter().collect();
            unsupported = UNSUPPORTED_OPERATIONS.iter().collect();
        }
        (Some(cap), None) => {
            caps.push((cap, None));
            parity = PARITY_OPERATIONS
                .iter()
                .filter(|op| parity_mentions(op, cap.id, None))
                .collect();
            deferred = DEFERRED_OPERATIONS
                .iter()
                .filter(|d| d.capability == cap.id)
                .collect();
            unsupported = UNSUPPORTED_OPERATIONS
                .iter()
                .filter(|u| u.capability == cap.id)
                .collect();
        }
        (wanted, Some(operation)) => {
            if let Some(op) = capability::parity_operation(operation) {
                caps = parity_capabilities(op)
                    .into_iter()
                    .filter(|c| wanted.is_none_or(|w| w.id == c.id))
                    .map(|c| (c, None))
                    .collect();
                parity = vec![op];
                deferred = DEFERRED_OPERATIONS
                    .iter()
                    .filter(|d| caps.iter().any(|(c, _)| c.id == d.capability))
                    .collect();
                unsupported = UNSUPPORTED_OPERATIONS
                    .iter()
                    .filter(|u| caps.iter().any(|(c, _)| c.id == u.capability))
                    .collect();
            } else if let Some(cap) = wanted.filter(|c| c.action(operation).is_some()) {
                caps.push((cap, Some(operation)));
                parity = PARITY_OPERATIONS
                    .iter()
                    .filter(|op| parity_mentions(op, cap.id, Some(operation)))
                    .collect();
                deferred = Vec::new();
            } else if let Some(d) = DEFERRED_OPERATIONS
                .iter()
                .find(|d| d.action == operation && wanted.is_none_or(|w| w.id == d.capability))
            {
                parity = Vec::new();
                deferred = vec![d];
            } else if let Some(u) = UNSUPPORTED_OPERATIONS
                .iter()
                .find(|u| u.action == operation && wanted.is_none_or(|w| w.id == u.capability))
            {
                parity = Vec::new();
                deferred = Vec::new();
                unsupported = vec![u];
            } else {
                let ids: Vec<&str> = PARITY_OPERATIONS.iter().map(|op| op.id).collect();
                return Err(format!(
                    "invalid operation `{operation}`: use a parity operation ({}), an action of the capability given, or a deferred or unsupported action",
                    ids.join(", ")
                ));
            }
        }
    }
    let detail = filter.capability.is_some() || filter.operation.is_some();
    let rows: Vec<Value> = caps
        .iter()
        .map(|(cap, only)| capability_row(cap, facts, detail, *only))
        .collect();

    let mut counts: Vec<(&str, usize)> = STATES.iter().map(|s| (*s, 0)).collect();
    for row in &rows {
        if let Some(state) = row["state"].as_str() {
            if let Some(count) = counts.iter_mut().find(|(s, _)| *s == state) {
                count.1 += 1;
            }
        }
    }
    let order = crate::tools::effective_transport_order(&facts.transports);
    let forbidden = facts.transports.forbidden();
    let mut text = format!(
        "{} capabilities ({}); {} parity operations; {} deferred operations; {} unsupported operations; transports {}",
        rows.len(),
        counts
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(s, n)| format!("{n} {s}"))
            .collect::<Vec<_>>()
            .join(", "),
        parity.len(),
        deferred.len(),
        unsupported.len(),
        crate::tools::transport_list(&order, " > "),
    );
    if !forbidden.is_empty() {
        text.push_str(&format!(
            "; forbidden {}",
            crate::tools::transport_list(&forbidden, ", ")
        ));
    }
    text.push('.');
    if !detail {
        text.push_str(
            " Pass capability or operation for error codes, mappings and actions in full.",
        );
    }

    let features: Map<String, Value> = registry_features()
        .into_iter()
        .map(|f| (f.to_string(), json!(built_feature(f))))
        .collect();
    let mut filter_value = Map::new();
    if let Some(capability) = &filter.capability {
        filter_value.insert("capability".into(), json!(capability));
    }
    if let Some(operation) = &filter.operation {
        filter_value.insert("operation".into(), json!(operation));
    }
    Ok(json!({
        "text": text,
        "discoveryVersion": DISCOVERY_VERSION,
        "surface": facts.surface.as_str(),
        "detail": detail,
        "filter": filter_value,
        "build": { "features": features },
        "config": {
            "learnedMemory": facts.learned_memory_enabled,
            "training": facts.training_enabled,
            "trainingOffReason": facts.training_off_reason,
            "intelligence": facts.intelligence_enabled,
            "offlineSync": facts.offline_sync_enabled,
        },
        "transports": {
            "order": order.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
            "forbidden": forbidden.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
            "warnings": facts.transport_warnings,
        },
        "states": STATES,
        "commonErrors": COMMON_ERRORS.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "capabilities": rows,
        "parity": parity.iter().map(|op| parity_value(op, Some(facts))).collect::<Vec<_>>(),
        "deferred": deferred.iter().copied().map(deferred_value).collect::<Vec<_>>(),
        "unsupported": unsupported.iter().copied().map(unsupported_value).collect::<Vec<_>>(),
        "deferredSections": deferred_sections(),
    }))
}

/// A text argument: absent, null or blank is `None`.
fn text_arg(params: &Value, key: &str) -> Result<Option<String>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let text = text.trim();
            Ok((!text.is_empty()).then(|| text.to_string()))
        }
        Some(_) => Err(format!("invalid {key}: it must be text")),
    }
}

/// `ax_capabilities` (read-only). A remote host answers for its own
/// configuration with the remote surface.
pub fn tool(root: &Path, params: &Value) -> Result<Value, String> {
    let filter = Filter {
        capability: text_arg(params, "capability")?,
        operation: text_arg(params, "operation")?,
    };
    let surface = if crate::offline_tool::is_remote_call() {
        Surface::Remote
    } else {
        Surface::Mcp
    };
    build(&Facts::gather(root, surface), &filter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(facts: &Facts) -> Value {
        build(facts, &Filter::default()).expect("summary")
    }

    fn row<'a>(answer: &'a Value, id: &str) -> &'a Value {
        answer["capabilities"]
            .as_array()
            .expect("capabilities")
            .iter()
            .find(|r| r["id"] == id)
            .unwrap_or_else(|| panic!("{id} missing"))
    }

    #[test]
    fn the_summary_covers_every_registry_entry_and_every_parity_and_deferred_operation() {
        let facts = Facts::defaults(Surface::Mcp);
        let answer = summary(&facts);
        let rows = answer["capabilities"].as_array().expect("capabilities");
        assert_eq!(rows.len(), CAPABILITIES.len());
        for (cap, row) in CAPABILITIES.iter().zip(rows) {
            assert_eq!(row["id"], cap.id);
            assert_eq!(row["version"], json!(cap.version));
            assert!(
                STATES.contains(&row["state"].as_str().unwrap_or("")),
                "{row}"
            );
            assert_eq!(row["idempotent"], json!(cap.idempotent), "{row}");
            for t in ["mcp", "cli", "rest"] {
                assert!(
                    STATES.contains(&row["transports"][t].as_str().unwrap_or("")),
                    "{row}"
                );
            }
            assert!(row["resolvedOrder"].is_array(), "{row}");
            assert_eq!(
                row["actions"].as_array().map_or(0, Vec::len),
                cap.actions.len(),
                "{row}"
            );
            // The summary leaves the per-transport detail out.
            assert!(row.get("errors").is_none(), "{row}");
        }
        let parity = answer["parity"].as_array().expect("parity");
        assert_eq!(parity.len(), PARITY_OPERATIONS.len());
        assert_eq!(parity.len(), 15);
        for (op, value) in PARITY_OPERATIONS.iter().zip(parity) {
            assert_eq!(value["id"], op.id);
            for t in ["mcp", "cli", "rest"] {
                let kind = value[t]["kind"].as_str().unwrap_or("");
                assert!(
                    ["mapping", "command", "exception"].contains(&kind),
                    "{value}"
                );
                for m in value[t]["mappings"].as_array().into_iter().flatten() {
                    assert!(m["mapping"].is_string(), "{op:?} {t}: {value}");
                    assert!(
                        STATES.contains(&m["state"].as_str().unwrap_or("")),
                        "{value}"
                    );
                }
            }
        }
        let deferred = answer["deferred"].as_array().expect("deferred");
        assert_eq!(deferred.len(), DEFERRED_OPERATIONS.len());
        for (d, value) in DEFERRED_OPERATIONS.iter().zip(deferred) {
            assert_eq!(value["action"], d.action);
            assert_eq!(value["state"], "deferred");
            assert_eq!(value["error"], "unsupported");
            assert_eq!(value["message"], json!(d.message()));
        }
        assert_eq!(
            answer["commonErrors"].as_array().map(Vec::len),
            Some(COMMON_ERRORS.len())
        );
        assert_eq!(answer["discoveryVersion"], json!(DISCOVERY_VERSION));
    }

    #[test]
    fn every_capability_has_a_full_row_with_its_errors_and_actions() {
        let facts = Facts::defaults(Surface::Cli);
        for cap in CAPABILITIES {
            let answer = build(
                &facts,
                &Filter {
                    capability: Some(cap.id.into()),
                    operation: None,
                },
            )
            .expect(cap.id);
            assert_eq!(answer["detail"], json!(true));
            let rows = answer["capabilities"].as_array().expect("rows");
            assert_eq!(rows.len(), 1, "{}", cap.id);
            let row = &rows[0];
            let errors: Vec<&str> = row["errors"]
                .as_array()
                .expect("errors")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let expected: Vec<&str> = cap.all_errors().iter().map(|c| c.as_str()).collect();
            assert_eq!(errors, expected, "{}", cap.id);
            for t in ["mcp", "cli", "rest"] {
                let entry = &row["transports"][t];
                assert!(
                    STATES.contains(&entry["state"].as_str().unwrap_or("")),
                    "{row}"
                );
                if entry["state"] != "available" {
                    assert!(entry["reason"].is_string(), "{row}");
                }
            }
            // REST: the route of the registry, or a stated reason.
            match cap.rest_route() {
                Some(route) => assert_eq!(row["transports"]["rest"]["route"], json!(route)),
                None => assert_eq!(row["transports"]["rest"]["state"], "unsupported"),
            }
            let actions = row["actions"].as_array().map_or(&[][..], Vec::as_slice);
            assert_eq!(actions.len(), cap.actions.len(), "{}", cap.id);
            for (spec, action) in cap.actions.iter().zip(actions) {
                assert_eq!(action["name"], spec.name);
                assert_eq!(action["grant"], spec.remote.as_str());
                assert_eq!(action["idempotent"], json!(spec.idempotent));
                assert_eq!(action["exception"].as_str(), spec.exception);
                if let Some(words) = spec.cli {
                    assert_eq!(
                        action["transports"]["cli"]["command"],
                        json!(format!("ax {words}"))
                    );
                }
            }
        }
    }

    #[test]
    fn states_follow_the_build_and_the_configuration() {
        let mut facts = Facts::defaults(Surface::Mcp);
        let answer = summary(&facts);
        let learned = row(&answer, "ax_learned_memory");
        assert_eq!(learned["state"], "disabled", "{learned}");
        let state_of = |row: &Value, name: &str| {
            row["actions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["name"] == name)
                .unwrap()["state"]
                .clone()
        };
        assert_eq!(state_of(learned, "status"), "available");
        assert_eq!(state_of(learned, "hardware"), "available");
        assert_eq!(state_of(learned, "train"), "disabled");
        assert_eq!(state_of(learned, "consolidate"), "disabled");

        // Learned memory on, training off: train only stays disabled.
        facts.learned_memory_enabled = true;
        facts.training_off_reason = Some("training is off: test".into());
        let answer = summary(&facts);
        let learned = row(&answer, "ax_learned_memory");
        assert_eq!(learned["state"], "available");
        assert_eq!(state_of(learned, "consolidate"), "available");
        assert_eq!(state_of(learned, "train"), "disabled");
        facts.training_enabled = true;
        facts.training_off_reason = None;
        let answer = summary(&facts);
        assert_eq!(
            state_of(row(&answer, "ax_learned_memory"), "train"),
            "available"
        );

        // Offline import off: sync is disabled.
        facts.offline_sync_enabled = false;
        let answer = summary(&facts);
        assert_eq!(state_of(row(&answer, "ax_offline"), "sync"), "disabled");
        assert_eq!(state_of(row(&answer, "ax_offline"), "status"), "available");

        // A Cargo feature that is not built: unsupported.
        for cap in CAPABILITIES.iter().filter(|c| c.feature.is_some()) {
            let built = built_feature(cap.feature.unwrap());
            let state = row(&answer, cap.id)["state"].clone();
            if built {
                assert_ne!(state, "unsupported", "{}", cap.id);
            } else {
                assert_eq!(state, "unsupported", "{}", cap.id);
            }
        }

        // Remote-only tools are unavailable on a local surface and
        // not-remote tools on the remote one.
        let local = summary(&Facts::defaults(Surface::Mcp));
        let remote = summary(&Facts::defaults(Surface::Remote));
        for cap in CAPABILITIES {
            if cap.feature.is_some_and(|f| !built_feature(f)) {
                continue;
            }
            match cap.remote {
                RemoteTier::RemoteOnly(_) => {
                    assert_eq!(row(&local, cap.id)["state"], "unavailable", "{}", cap.id);
                }
                RemoteTier::NotRemote => {
                    assert_eq!(row(&remote, cap.id)["state"], "unavailable", "{}", cap.id);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn a_forbidden_transport_is_prohibited_and_left_out_of_the_resolved_order() {
        let mut facts = Facts::defaults(Surface::Mcp);
        facts.transports.permissions.cli = false;
        let answer = build(
            &facts,
            &Filter {
                capability: Some("ax_status".into()),
                operation: None,
            },
        )
        .unwrap();
        let row = &answer["capabilities"][0];
        assert_eq!(row["transports"]["cli"]["state"], "prohibited", "{row}");
        assert_eq!(row["transports"]["mcp"]["state"], "available", "{row}");
        assert_eq!(row["transports"]["rest"]["state"], "unavailable", "{row}");
        assert_eq!(row["transports"]["rest"]["reason"], NO_REMOTE_HOST, "{row}");
        let order: Vec<&str> = row["resolvedOrder"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(!order.contains(&"cli"), "{row}");
        assert_eq!(order.first(), Some(&"mcp"), "{row}");
        assert_eq!(answer["transports"]["forbidden"], json!(["cli"]));
    }

    #[test]
    fn filters_narrow_the_answer_and_unknown_names_are_invalid() {
        let facts = Facts::defaults(Surface::Cli);
        let graph = build(
            &facts,
            &Filter {
                capability: None,
                operation: Some("graph".into()),
            },
        )
        .unwrap();
        assert_eq!(graph["parity"].as_array().unwrap().len(), 1);
        assert_eq!(graph["capabilities"].as_array().unwrap().len(), 6);

        let train = build(
            &facts,
            &Filter {
                capability: Some("ax_learned_memory".into()),
                operation: Some("train".into()),
            },
        )
        .unwrap();
        let actions = train["capabilities"][0]["actions"].as_array().unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["name"], "train");
        assert!(actions[0]["exception"].is_string());

        let query = build(
            &facts,
            &Filter {
                capability: None,
                operation: Some("query".into()),
            },
        )
        .unwrap();
        assert_eq!(query["deferred"].as_array().unwrap().len(), 1);
        assert_eq!(query["deferred"][0]["step"], "P10");

        for filter in [
            Filter {
                capability: Some("ax_nothing".into()),
                operation: None,
            },
            Filter {
                capability: None,
                operation: Some("nothing".into()),
            },
            Filter {
                capability: Some("ax_status".into()),
                operation: Some("train".into()),
            },
        ] {
            let error = build(&facts, &filter).expect_err("invalid");
            assert_eq!(
                crate::tools::error_code_for("ax_capabilities", &error),
                Some(crate::tools::ErrorCode::Invalid),
                "{error}"
            );
        }
    }

    #[test]
    fn the_parity_matrix_has_every_operation_and_no_state() {
        let matrix = parity_matrix();
        assert_eq!(matrix.len(), 15);
        for op in &matrix {
            for t in ["mcp", "cli", "rest"] {
                for m in op[t]["mappings"].as_array().into_iter().flatten() {
                    assert!(m.get("state").is_none(), "{op}");
                    assert!(m["mapping"].is_string(), "{op}");
                }
            }
        }
        let turns = matrix.iter().find(|op| op["id"] == "turns").unwrap();
        assert_eq!(turns["mcp"]["kind"], "exception");
        assert_eq!(turns["rest"]["kind"], "exception");
        assert_eq!(
            turns["cli"]["commands"],
            json!(["ax turn begin", "ax turn finish"])
        );
        let plans = matrix.iter().find(|op| op["id"] == "plans").unwrap();
        assert_eq!(plans["cli"]["mappings"][0]["mapping"], "ax specs plan");
        assert_eq!(
            plans["mcp"]["mappings"][0]["mapping"],
            "ax_specs action=plan"
        );
        let markdown = parity_markdown();
        for op in PARITY_OPERATIONS {
            assert!(markdown.contains(&format!("(`{}`)", op.id)), "{markdown}");
        }
        assert_eq!(
            markdown.matches("\n| ").count(),
            1 + PARITY_OPERATIONS.len()
        );
        for d in DEFERRED_OPERATIONS {
            assert!(markdown.contains(&format!("action `{}`", d.action)));
        }
    }

    #[test]
    fn the_answer_names_no_local_path() {
        let mut facts = Facts::defaults(Surface::Remote);
        facts.probe.cli_executable = Some("/very/secret/bin/ax".into());
        let text = summary(&facts).to_string();
        assert!(!text.contains("/very/secret"), "{text}");
    }

    /// P12-SV-F05: a remote caller gets the transports the host enforces,
    /// not the warnings of the host's own configuration files.
    #[test]
    fn a_remote_answer_leaves_out_the_hosts_configuration_warnings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"transports":{"rest":false,"no_such_key":1}}"#,
        )
        .unwrap();
        let local = Facts::gather(dir.path(), Surface::Mcp);
        assert!(!local.transport_warnings.is_empty());
        let remote = Facts::gather(dir.path(), Surface::Remote);
        assert!(remote.transport_warnings.is_empty());
        assert!(!remote.transports.allows(Transport::Rest));
    }

    /// P13 plan decision 3: the deferred AX Admin sections are data of
    /// every answer, whatever the filter, and none of them is a capability
    /// or an action the answer lists.
    #[test]
    fn discovery_reports_deferred_sections() {
        for surface in [Surface::Mcp, Surface::Cli, Surface::Remote] {
            let facts = Facts::defaults(surface);
            for filter in [
                Filter::default(),
                Filter {
                    capability: Some("ax_learned_memory".into()),
                    operation: None,
                },
            ] {
                let answer = build(&facts, &filter).expect("answer");
                assert_eq!(answer["discoveryVersion"], json!(1), "additive field");
                let sections = answer["deferredSections"].as_array().expect("sections");
                assert_eq!(sections.len(), DEFERRED_SECTIONS.len());
                for (s, value) in DEFERRED_SECTIONS.iter().zip(sections) {
                    assert_eq!(value["id"], s.id);
                    assert_eq!(value["title"], s.title);
                    assert_eq!(value["step"], s.step);
                    assert_eq!(value["state"], "deferred");
                    assert_eq!(value["reason"], s.reason);
                    assert_eq!(value["operations"], json!(s.operations));
                    assert_eq!(value["message"], json!(s.message()));
                    assert!(
                        answer["capabilities"]
                            .as_array()
                            .expect("rows")
                            .iter()
                            .all(|row| row["id"] != s.id
                                && row["actions"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .all(|a| a["name"] != s.id)),
                        "{} is not a capability or an action",
                        s.id
                    );
                }
            }
        }
        let ids: Vec<&str> = deferred_sections()
            .iter()
            .filter_map(|v| v["id"].as_str().and_then(capability::deferred_section))
            .map(|s| s.id)
            .collect();
        assert_eq!(
            ids,
            [
                "models_and_approval",
                "evaluation_comparison",
                "scheduling",
                "learned_routing",
                "benchmarks",
                // P14 plan decision 7.
                "learned_artifact_replication"
            ]
        );
    }

    /// P13-R01: `ax_admin` is served remotely and by `ax admin`, not by the
    /// local stdio MCP server; discovery says so with the stated exception.
    #[test]
    fn ax_admin_is_not_served_on_the_local_mcp_surface() {
        let admin = capability::get("ax_admin").expect("ax_admin");
        assert_eq!(
            local_mcp_exception(admin),
            Some(capability::ADMIN_LOCAL_MCP_EXCEPTION)
        );
        let local = summary(&Facts::defaults(Surface::Mcp));
        let row_local = row(&local, "ax_admin");
        assert_eq!(row_local["state"], "unavailable", "{row_local}");
        assert_eq!(
            row_local["reason"],
            json!(capability::ADMIN_LOCAL_MCP_EXCEPTION)
        );
        for action in row_local["actions"].as_array().expect("actions") {
            assert_eq!(action["state"], "unavailable", "{action}");
        }
        // The CLI reaches it through `ax admin`, a remote host serves it.
        for surface in [Surface::Cli, Surface::Remote] {
            let answer = summary(&Facts::defaults(surface));
            assert_eq!(
                row(&answer, "ax_admin")["state"],
                "available",
                "{surface:?}"
            );
        }
        let full = build(
            &Facts::defaults(Surface::Cli),
            &Filter {
                capability: Some("ax_admin".into()),
                operation: None,
            },
        )
        .expect("ax_admin");
        let transports = &full["capabilities"][0]["transports"];
        assert_eq!(transports["mcp"]["route"], "POST /projects/{project}/mcp");
        assert_eq!(transports["cli"]["command"], "ax admin");
        assert!(transports["cli"].get("tool").is_none(), "{transports}");
        // No other capability served remotely and by the CLI is off the
        // local MCP server.
        for cap in CAPABILITIES.iter().filter(|c| c.id != "ax_admin") {
            assert_eq!(local_mcp_exception(cap), None, "{}", cap.id);
        }
    }
}

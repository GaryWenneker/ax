//! The capability registry: one data entry per ax tool (ADR-001 of
//! AX-SPEC-INTELLIGENCE-001), and the stable error taxonomy (ADR-002).
//!
//! This crate is pure data. It decides nothing by itself: `ax-mcp` derives its
//! discovery tiers (`tool_filter`) and its remote permission tiers
//! (`remote::server`) from [`CAPABILITIES`], and snapshot tests there pin the
//! derived lists to the literal lists they replaced.
//!
//! It is its own crate, with no dependency but `serde_json`, so that every
//! consumer can read it: `ax-mcp` and `ax-admin` through the re-export
//! `ax_remote_client::capability` (ADR-001's home), and `ax-policy`, which
//! generates agent instructions from it (spec P03.A), without a network stack.
//!
//! P12.A (plan `P12-plan.md` decisions 1–3) adds per-action metadata
//! ([`actions`]), per-capability error codes ([`Capability::errors`]), the
//! parity set of spec section 3 ([`parity`]), the deferred Learned Memory
//! operations ([`deferred`](mod@deferred)) and the REST route of every remotely served
//! tool ([`rest_route`]).
//!
//! P13 (plan `P13-plan.md` round R01) adds the names AX Admin uses: the
//! read-only `ax_admin` capability (actions `log` and `governance`, not on
//! the local stdio MCP server), the `ax_learned_memory` action `list`, the
//! `ax_seeding` action table with `instructions` and `repair`, and the
//! deferred admin sections ([`DEFERRED_SECTIONS`]).
//!
//! P14 (plan `P14-plan.md` round R01) adds the `ax_learned_memory` actions
//! `affected` (an admin read) and `sweep` (an admin write) of the deletion
//! contract, and the deferred section `learned_artifact_replication`.

use serde_json::{json, Value};

pub mod actions;
pub mod deferred;
pub mod parity;

pub use actions::{ActionSpec, RemoteGrant, ADMIN_LOCAL_MCP_EXCEPTION};
pub use deferred::{
    deferred, deferred_by_cli, deferred_learned_memory_action, deferred_section,
    is_deferred_learned_memory_action, is_refused_learned_memory_action, refused_by_cli,
    refused_learned_memory_action, refused_operation, unsupported_operation, DeferredOperation,
    DeferredSection, UnsupportedOperation, DEFERRED_OPERATIONS, DEFERRED_SECTIONS,
    UNSUPPORTED_OPERATIONS,
};
pub use parity::{
    parity_operation, ParityBinding, ParityMapping, ParityOperation, ParityTransport,
    PARITY_OPERATIONS,
};

/// How a tool shows up in the local MCP `tools/list` (`ax_mcp::tool_filter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Discovery {
    /// Always listed, whatever `AX_MCP_TOOLS` says (`CORE_TOOLS`).
    Core,
    /// Named by shipped policy but kept out of the default catalog on purpose:
    /// listed only when `AX_MCP_TOOLS` opts in (`GATED_BY_DESIGN`).
    GatedByDesign,
    /// Listed only when `AX_MCP_TOOLS` opts in, or not part of the local
    /// catalog at all (remote-only tools).
    Unlisted,
}

/// Which remote MCP tier a tool belongs to (`ax_mcp::remote::server`).
///
/// | Tier | Old list | Remote gate |
/// |---|---|---|
/// | `Context` | `CONTEXT_TOOLS` | `tool_permitted`: any project grant; per-action writes need the write grant |
/// | `Write` | `WRITE_TOOLS` | `tool_permitted`: the write grant |
/// | `ContextGated` | none | `tool_permitted` decides read/write by the tool's action classifier |
/// | `Admin` | `ADMIN_TOOLS` | `admin_tool_permitted`: the admin grant; not in `ADMIN_MUTATING_TOOLS` (see below) |
/// | `AdminMutating` | `ADMIN_TOOLS` and `ADMIN_MUTATING_TOOLS` | admin grant; a write action runs alone on the project (`admin_call_mutates`) |
/// | `RemoteOnly(gate)` | none | the named gate function in `remote::server`; the tool has its own `definition()` |
/// | `NotRemote` | none | refused remotely ("Tool is unavailable remotely") |
///
/// `Admin` does not mean read-only. Most `Admin` tools only read, but
/// `ax_offline` writes when `offline_writes` says so, and
/// `admin_call_mutates` then runs that call alone on the project like an
/// `AdminMutating` one. `ax_sessions` (`sessions_end_resume_repair`) and
/// `ax_settings` (`settings_set`) also write for some actions, without that
/// project lock. A tool's [`ActionWrites`] says whether a call writes; the
/// tier only says which grant it needs and whether `admin_call_mutates`
/// treats it as mutating by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteTier {
    Context,
    Write,
    ContextGated,
    Admin,
    AdminMutating,
    /// The name of the gate function that decides who may call it.
    RemoteOnly(&'static str),
    NotRemote,
}

impl RemoteTier {
    /// Member of the old `ADMIN_TOOLS` list.
    pub const fn is_admin(self) -> bool {
        matches!(self, Self::Admin | Self::AdminMutating)
    }
}

/// The client-token scope (`ax:clients` tokens, `client_tool_permitted` in
/// `ax_mcp::remote::server`) a call needs before any project gate runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientScope {
    /// One scope for every action.
    Fixed(&'static str),
    /// `read` for read actions, `write` when the tool's action classifier
    /// ([`ActionWrites::PerAction`]) says the call writes.
    PerAction {
        read: &'static str,
        write: &'static str,
    },
    /// Admin-only. The client pre-check is [`ADMIN_GRANT_CLIENT_PRECHECK`]; the
    /// decision is the project's admin grant (`admin_tool_permitted`), which a
    /// client token never holds, so a client token never reaches the tool. Kept
    /// as a pre-check (not a refusal) so a client sees the same answer as
    /// before: "Tool is unavailable remotely". This closes P02-I-F003: the
    /// scope of `ax_intelligence` is no longer an implicit fall-through.
    AdminGrant,
    /// Decided by the tool's own gate ([`RemoteTier::RemoteOnly`]); the client
    /// pre-check lets every client through.
    OwnGate,
    /// Not served remotely; no client scope applies.
    NotRemote,
}

/// The client pre-check scope of an [`ClientScope::AdminGrant`] tool.
pub const ADMIN_GRANT_CLIENT_PRECHECK: &str = "context:read";

impl ClientScope {
    /// The client scope a call needs. `writes` is the result of the tool's
    /// action classifier for this call. `None`: no client scope is checked
    /// (own gate, or not remote).
    pub const fn required(self, writes: bool) -> Option<&'static str> {
        match self {
            Self::Fixed(scope) => Some(scope),
            Self::PerAction { read, write } => Some(if writes { write } else { read }),
            Self::AdminGrant => Some(ADMIN_GRANT_CLIENT_PRECHECK),
            Self::OwnGate | Self::NotRemote => None,
        }
    }
}

/// Whether a call changes state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionWrites {
    /// Reads only.
    Never,
    /// Every call changes project state.
    Always,
    /// Changes only the calling chat's working state (notes, transcript,
    /// stash, turn records), not shared project state. Threat T15 reviews
    /// these for the remote `ax:context` tier.
    ChatState,
    /// Depends on the action. The value names the classifier. Those that
    /// exist as functions in `ax-mcp`: `memory_manage_writes`, `specs_writes`,
    /// `budget_writes`, `offline_writes`, `seeding_writes`,
    /// `intelligence_writes`, `learned_memory_admin`. The others describe the rule inline in the
    /// remote gates (`policy_capture_save`: `action=save`;
    /// `policy_manage_not_get`: any action but `get`;
    /// `policy_index_not_history`: any action but `history`) or, for tools
    /// that are not remote, a rule no gate uses yet.
    PerAction(&'static str),
}

/// How the CLI reaches a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliMapping {
    /// `ax tool <id>` calls it (every tool of the local MCP pipeline). False
    /// for a remote-only tool ([`RemoteTier::RemoteOnly`]) and for a tool
    /// that the local stdio MCP server does not serve by a stated exception
    /// (`ax_admin`, [`ADMIN_LOCAL_MCP_EXCEPTION`]); the CLI then reaches it
    /// only through its native subcommand.
    pub tool: bool,
    /// A native subcommand of the same purpose, where one is known.
    pub native: Option<&'static str>,
}

/// A REST route that reaches the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestMapping {
    pub path: &'static str,
    pub methods: &'static [&'static str],
}

/// One tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capability {
    pub id: &'static str,
    pub version: u32,
    pub discovery: Discovery,
    /// Named by the shipped policy rules or IDE bootstrap text
    /// (`POLICY_REFERENCED_TOOLS`). Such a tool is always `Core` or
    /// `GatedByDesign`; this is a flag, not a discovery tier, because the old
    /// list overlaps both.
    pub policy_referenced: bool,
    pub remote: RemoteTier,
    pub client_scope: ClientScope,
    pub action_writes: ActionWrites,
    /// The Cargo feature of `ax-mcp` the tool needs; `None`: always built.
    pub feature: Option<&'static str>,
    pub cli: CliMapping,
    /// A dedicated REST route. Without one, a remotely served tool is reached
    /// over REST through [`GENERIC_TOOL_ROUTE`]; see [`rest_route`].
    pub rest: Option<RestMapping>,
    /// Why the tool has no REST route at all, when that is a stated exception
    /// to the parity rule of AX-SPEC-INTELLIGENCE-001 section 0.1 ("MCP/CLI/REST
    /// mappings or explicitly justified exceptions"). A tool has a
    /// [`RestMapping`] or a reason here, never both. Since P12 the parity
    /// exceptions are [`PARITY_OPERATIONS`] data and no entry sets this; the
    /// field stays for its readers in other crates.
    pub rest_exception: Option<&'static str>,
    /// A repeat call with the same arguments has the same effect.
    pub idempotent: bool,
    /// Per-action metadata of a multi-action tool ([`ActionSpec`]); empty for
    /// a tool without actions or whose actions are not tabled yet.
    pub actions: &'static [ActionSpec],
    /// Error codes a call can return beyond [`COMMON_ERRORS`], from what the
    /// dispatch returns (`ax_mcp::tools::error_code_for`).
    pub errors: &'static [ErrorCode],
    /// Actions of a tool in a lower remote tier that need the project admin
    /// grant remotely, over remote MCP and REST alike, and are written to the
    /// admin log (owner decision OD-40). Local use is unchanged. Empty for
    /// most tools; see [`remote_admin_action`].
    pub remote_admin_actions: &'static [&'static str],
}

const fn cap(
    id: &'static str,
    discovery: Discovery,
    remote: RemoteTier,
    client_scope: ClientScope,
    action_writes: ActionWrites,
) -> Capability {
    Capability {
        id,
        version: 1,
        discovery,
        policy_referenced: false,
        remote,
        client_scope,
        action_writes,
        feature: None,
        cli: CliMapping {
            tool: !matches!(remote, RemoteTier::RemoteOnly(_)),
            native: None,
        },
        rest: None,
        rest_exception: None,
        idempotent: matches!(action_writes, ActionWrites::Never),
        actions: &[],
        errors: &[],
        remote_admin_actions: &[],
    }
}

impl Capability {
    const fn by_policy(self) -> Self {
        Capability {
            policy_referenced: true,
            ..self
        }
    }

    const fn with_feature(self, feature: &'static str) -> Self {
        Capability {
            feature: Some(feature),
            ..self
        }
    }

    const fn with_native(self, native: &'static str) -> Self {
        Capability {
            cli: CliMapping {
                tool: self.cli.tool,
                native: Some(native),
            },
            ..self
        }
    }

    const fn with_rest(self, rest: RestMapping) -> Self {
        Capability {
            rest: Some(rest),
            ..self
        }
    }

    const fn with_actions(self, actions: &'static [ActionSpec]) -> Self {
        Capability { actions, ..self }
    }

    /// Not on the local stdio MCP pipeline, so `ax tool <id>` does not reach
    /// it; every action states why ([`ActionSpec::exception`]).
    const fn without_local_mcp(self) -> Self {
        Capability {
            cli: CliMapping {
                tool: false,
                native: self.cli.native,
            },
            ..self
        }
    }

    const fn with_errors(self, errors: &'static [ErrorCode]) -> Self {
        Capability { errors, ..self }
    }

    /// Actions that need the admin grant remotely although the tool's tier
    /// does not (OD-40).
    const fn with_remote_admin_actions(self, actions: &'static [&'static str]) -> Self {
        Capability {
            remote_admin_actions: actions,
            ..self
        }
    }

    /// The client scope this call needs, given the result of the tool's
    /// action classifier.
    pub const fn client_scope_for(&self, writes: bool) -> Option<&'static str> {
        self.client_scope.required(writes)
    }

    /// The metadata of one action ([`Capability::actions`]).
    pub fn action(&self, name: &str) -> Option<&'static ActionSpec> {
        self.actions.iter().find(|a| a.name == name)
    }

    /// Every error code a call can return: [`COMMON_ERRORS`], then
    /// [`Capability::errors`].
    pub fn all_errors(&self) -> Vec<ErrorCode> {
        COMMON_ERRORS.iter().chain(self.errors).copied().collect()
    }

    /// Whether a remote host serves the tool (any tier but `NotRemote`).
    pub const fn served_remotely(&self) -> bool {
        !matches!(self.remote, RemoteTier::NotRemote)
    }

    /// [`rest_route`] of this capability.
    pub fn rest_route(&self) -> Option<String> {
        rest_route(self)
    }
}

/// The error codes any call can return, whatever the tool (ADR-002): an
/// unknown tool or action, or a feature that is not built (`unsupported`); a
/// transport or dependency that cannot serve it (`unavailable`); the
/// transport's authentication and grants (`unauthenticated`,
/// `unauthorised`); a prohibited transport or a policy refusal
/// (`prohibited`); rejected arguments (`invalid`); a timeout whose effect is
/// not known (`timeout_uncertain`); and a fault in ax (`internal`).
/// [`Capability::errors`] lists what a tool returns beyond these.
pub const COMMON_ERRORS: &[ErrorCode] = &[
    ErrorCode::Unsupported,
    ErrorCode::Unavailable,
    ErrorCode::Unauthenticated,
    ErrorCode::Unauthorised,
    ErrorCode::Prohibited,
    ErrorCode::Invalid,
    ErrorCode::TimeoutUncertain,
    ErrorCode::Internal,
];

/// The REST route of every remotely served tool without a dedicated one
/// (ADR-003, P12 decision 4): `POST` runs `tools/call` through the remote
/// MCP pipeline with the caller's own bearer (`GET` for read-only calls).
/// `{project}` is the project id on the host, `{tool}` the tool id.
pub const GENERIC_TOOL_ROUTE: &str = "/v1/projects/{project}/tools/{tool}";

/// The discovery route (`ax_capabilities`, P12 decision 5).
pub const CAPABILITIES_ROUTE: &str = "/v1/projects/{project}/capabilities";

/// The OpenAPI document of the REST surface, generated from this registry.
pub const OPENAPI_ROUTE: &str = "/v1/openapi.json";

/// The REST route of a capability: its dedicated [`RestMapping`] path, else
/// [`GENERIC_TOOL_ROUTE`] with `{tool}` filled in when a remote host serves
/// the tool, else `None` (a `NotRemote` tool). `{project}` stays a
/// placeholder. Feature gating is the caller's: a tool whose Cargo feature
/// is off is served by no build.
pub fn rest_route(cap: &Capability) -> Option<String> {
    if let Some(rest) = cap.rest {
        return Some(rest.path.to_string());
    }
    cap.served_remotely()
        .then(|| GENERIC_TOOL_ROUTE.replace("{tool}", cap.id))
}

use ActionWrites::{Always, ChatState, Never, PerAction};
use Discovery::{Core, GatedByDesign, Unlisted};
use RemoteTier::{AdminMutating, ContextGated, NotRemote, RemoteOnly};

const CONTEXT_READ: ClientScope = ClientScope::Fixed("context:read");
const SHARE_READ: ClientScope = ClientScope::Fixed("share:read");
const SHARE_RW: ClientScope = ClientScope::PerAction {
    read: "share:read",
    write: "share:write",
};
const ADMIN: ClientScope = ClientScope::AdminGrant;
const OWN: ClientScope = ClientScope::OwnGate;
const LOCAL: ClientScope = ClientScope::NotRemote;

const INTELLIGENCE_REST: RestMapping = RestMapping {
    path: "/v1/projects/{project}/intelligence/{action}",
    methods: &["GET", "POST"],
};

/// The dedicated REST mapping of `ax_capabilities` (P12 decision 4).
const CAPABILITIES_REST: RestMapping = RestMapping {
    path: CAPABILITIES_ROUTE,
    methods: &["GET"],
};

/// Every tool, one entry each. Order: the admin tools keep the order of the
/// old `ADMIN_TOOLS` list relative to each other, because the remote
/// `tools/list` appends them in that order.
pub static CAPABILITIES: &[Capability] = &[
    // Remote context tier.
    cap(
        "ax_preflight",
        Core,
        RemoteTier::Context,
        ClientScope::Fixed("preflight:read"),
        ChatState,
    )
    .by_policy()
    .with_native("preflight"),
    cap("ax_rules", Core, RemoteTier::Context, SHARE_READ, Never)
        .by_policy()
        .with_native("policy match"),
    cap("ax_skill", Core, RemoteTier::Context, SHARE_READ, Never)
        .by_policy()
        .with_native("policy skill"),
    cap(
        "ax_agents",
        Unlisted,
        RemoteTier::Context,
        SHARE_READ,
        Never,
    )
    .with_native("policy agents"),
    cap("ax_guard", Core, RemoteTier::Context, SHARE_READ, Never)
        .by_policy()
        .with_native("policy guard"),
    cap("ax_explore", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("explore"),
    cap("ax_search", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("query"),
    cap("ax_node", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("node"),
    cap("ax_callers", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("callers"),
    cap("ax_callees", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("callees"),
    cap("ax_impact", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("impact"),
    cap("ax_path", Core, RemoteTier::Context, CONTEXT_READ, Never).with_native("path"),
    cap("ax_cycles", Core, RemoteTier::Context, CONTEXT_READ, Never).with_native("cycles"),
    cap("ax_api", Core, RemoteTier::Context, CONTEXT_READ, Never).with_native("api"),
    cap("ax_context", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("context"),
    cap(
        "ax_session",
        Core,
        RemoteTier::Context,
        CONTEXT_READ,
        ChatState,
    )
    .by_policy()
    .with_native("session")
    .with_actions(actions::SESSION_ACTIONS),
    cap(
        "ax_durable",
        Core,
        RemoteTier::Context,
        CONTEXT_READ,
        ChatState,
    )
    .by_policy()
    .with_native("durable"),
    cap(
        "ax_affected",
        Core,
        RemoteTier::Context,
        CONTEXT_READ,
        Never,
    )
    .by_policy()
    .with_native("affected"),
    cap(
        "ax_insights",
        Core,
        RemoteTier::Context,
        CONTEXT_READ,
        Never,
    )
    .by_policy()
    .with_native("insights"),
    cap(
        "ax_graph",
        Unlisted,
        RemoteTier::Context,
        CONTEXT_READ,
        Never,
    ),
    cap("ax_report", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("report"),
    cap("ax_status", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("status"),
    cap(
        "ax_recall",
        Core,
        RemoteTier::Context,
        ClientScope::Fixed("memory:read"),
        Never,
    )
    .by_policy()
    .with_native("recall"),
    cap(
        "ax_history",
        Core,
        RemoteTier::Context,
        ClientScope::Fixed("memory:read"),
        Never,
    )
    .with_native("history"),
    // The answer model's jobs (merge of main f0748efa): a read grant is
    // enough. Choosing or probing this machine's answer CLI (`backend`,
    // `test`) changes or runs something for every project on the host, so
    // remotely it needs the admin grant and is written to the admin log
    // (OD-40, `ANSWER_REMOTE_ADMIN_ACTIONS`); the client pre-check of a
    // client token stays `admin:nodes`, and a client token never holds the
    // admin grant.
    cap(
        "ax_answer",
        Unlisted,
        RemoteTier::Context,
        ClientScope::PerAction {
            read: "memory:read",
            write: "admin:nodes",
        },
        PerAction("answer_backends_writes"),
    )
    .with_native("answer")
    .with_remote_admin_actions(ANSWER_REMOTE_ADMIN_ACTIONS),
    cap("ax_expand", Core, RemoteTier::Context, CONTEXT_READ, Never).with_native("cache expand"),
    cap(
        "ax_stash",
        Core,
        RemoteTier::Context,
        CONTEXT_READ,
        ChatState,
    )
    .with_native("cache stash"),
    cap(
        "ax_cache_status",
        Core,
        RemoteTier::Context,
        CONTEXT_READ,
        Never,
    )
    .with_native("cache status"),
    // Discovery (P12 decision 5): unlisted, so the `tools/list` size does not
    // change; read-only with any project grant; REST by its own route.
    cap(
        "ax_capabilities",
        Unlisted,
        RemoteTier::Context,
        CONTEXT_READ,
        Never,
    )
    .with_native("capabilities")
    .with_rest(CAPABILITIES_REST),
    cap(
        "ax_policy_capture",
        Core,
        RemoteTier::Context,
        SHARE_RW,
        PerAction("policy_capture_save"),
    )
    .by_policy()
    .with_native("policy capture"),
    // Remote write tier.
    cap(
        "ax_remember",
        Core,
        RemoteTier::Write,
        ClientScope::Fixed("memory:write"),
        Always,
    )
    .by_policy()
    .with_native("remember")
    .with_errors(&[ErrorCode::Conflict]),
    // Context scope, read/write decided per action by `tool_permitted`.
    cap(
        "ax_memory_manage",
        Unlisted,
        ContextGated,
        ClientScope::PerAction {
            read: "memory:read",
            write: "memory:write",
        },
        PerAction("memory_manage_writes"),
    )
    .with_native("memory"),
    // Project intelligence (merge of main f0748efa): project notes, versioned
    // artifacts and the intel review. Reads with any project grant, changes
    // with the write grant (`tool_permitted`); offered remotely by
    // `rewrite_tool_list`.
    cap(
        "ax_project_memory",
        Core,
        ContextGated,
        ClientScope::PerAction {
            read: "memory:read",
            write: "memory:write",
        },
        PerAction("project_memory_writes"),
    )
    .by_policy()
    .with_native("notes"),
    cap(
        "ax_artifact",
        Core,
        ContextGated,
        ClientScope::PerAction {
            read: "memory:read",
            write: "memory:write",
        },
        PerAction("intel_writes"),
    )
    .by_policy()
    .with_native("artifact"),
    cap(
        "ax_intel",
        GatedByDesign,
        ContextGated,
        ClientScope::PerAction {
            read: "memory:read",
            write: "memory:write",
        },
        PerAction("intel_writes"),
    )
    .by_policy()
    .with_native("intel"),
    // Remote admin tier, in the order of the old `ADMIN_TOOLS`.
    cap("ax_sync", Core, AdminMutating, ADMIN, Always)
        .by_policy()
        .with_native("sync"),
    cap("ax_index", GatedByDesign, AdminMutating, ADMIN, Always)
        .by_policy()
        .with_native("index"),
    cap(
        "ax_policy_index",
        GatedByDesign,
        AdminMutating,
        ADMIN,
        PerAction("policy_index_not_history"),
    )
    .by_policy()
    .with_native("policy index"),
    cap("ax_files", Unlisted, RemoteTier::Admin, ADMIN, Never).with_native("files"),
    cap("ax_cost", Core, RemoteTier::Admin, ADMIN, Never),
    cap("ax_tool_economics", Core, RemoteTier::Admin, ADMIN, Never),
    cap(
        "ax_budget",
        Unlisted,
        AdminMutating,
        ADMIN,
        PerAction("budget_writes"),
    )
    .with_native("budget"),
    cap(
        "ax_offline",
        GatedByDesign,
        RemoteTier::Admin,
        ClientScope::Fixed("memory:write"),
        PerAction("offline_writes"),
    )
    .with_native("offline")
    .with_actions(actions::OFFLINE_ACTIONS)
    .with_errors(&[ErrorCode::Disabled]),
    // Model management (merge of main f0748efa): a change (`pull`, `use`,
    // `off`, ...) needs `admin:nodes` on a client token.
    cap(
        "ax_neural_model",
        Unlisted,
        RemoteTier::Admin,
        ClientScope::PerAction {
            read: "context:read",
            write: "admin:nodes",
        },
        PerAction("model_tool_writes"),
    )
    .with_native("model"),
    cap(
        "ax_optimization_advice",
        Core,
        RemoteTier::Admin,
        ADMIN,
        Never,
    )
    .with_native("agent optimize"),
    cap("ax_logs", Unlisted, RemoteTier::Admin, ADMIN, Never),
    cap(
        "ax_policy_manage",
        Unlisted,
        AdminMutating,
        SHARE_RW,
        PerAction("policy_manage_not_get"),
    ),
    // P13 plan decision 2: `instructions` (read) and `repair` (write) join
    // the schema's actions; `seeding_writes` counts `repair` as a write.
    cap(
        "ax_seeding",
        Unlisted,
        AdminMutating,
        SHARE_RW,
        PerAction("seeding_writes"),
    )
    .with_actions(actions::SEEDING_ACTIONS),
    cap(
        "ax_sessions",
        Unlisted,
        RemoteTier::Admin,
        ADMIN,
        PerAction("sessions_end_resume_repair"),
    )
    .with_native("sessions")
    .with_actions(actions::SESSIONS_ACTIONS),
    cap(
        "ax_specs",
        Unlisted,
        AdminMutating,
        SHARE_RW,
        PerAction("specs_writes"),
    )
    .with_native("specs")
    .with_actions(actions::SPECS_ACTIONS),
    cap(
        "ax_settings",
        Unlisted,
        RemoteTier::Admin,
        ADMIN,
        PerAction("settings_set"),
    )
    .with_native("settings"),
    // Merge of main f0748efa: read-only remotely (manifest, artifact);
    // `replay` is refused by the remote server.
    cap(
        "ax_delivery",
        Unlisted,
        RemoteTier::Admin,
        ADMIN,
        PerAction("delivery_replay"),
    )
    .with_native("delivery"),
    cap("ax_neural_status", Core, RemoteTier::Admin, ADMIN, Never).with_native("neural status"),
    // Read-only Neural Intelligence answers, admin remotely since main
    // f0748efa (they were local-only before).
    cap("ax_neural_search", Core, RemoteTier::Admin, ADMIN, Never).with_native("neural search"),
    cap("ax_neural_rank", Core, RemoteTier::Admin, ADMIN, Never).with_native("neural rank"),
    cap("ax_neural_predict", Core, RemoteTier::Admin, ADMIN, Never).with_native("neural predict"),
    cap("ax_neural_explain", Core, RemoteTier::Admin, ADMIN, Never).with_native("neural explain"),
    cap(
        "ax_neural_model_list",
        Core,
        RemoteTier::Admin,
        ADMIN,
        Never,
    )
    .with_native("neural models"),
    cap(
        "ax_neural_model_status",
        Core,
        RemoteTier::Admin,
        ADMIN,
        Never,
    )
    .with_native("neural model-status"),
    cap(
        "ax_intelligence",
        Unlisted,
        AdminMutating,
        ADMIN,
        PerAction("intelligence_writes"),
    )
    .with_feature("intelligence")
    .with_native("intelligence")
    .with_rest(INTELLIGENCE_REST)
    .with_errors(&[ErrorCode::Disabled]),
    // Learned memory (AX-SPEC-INTELLIGENCE-001 P06–P08): the read actions
    // (`actions::LEARNED_MEMORY_ACTIONS`) read with any project grant (the
    // context tier, through `tool_permitted`); the others need the admin
    // grant. A call without a read action counts as admin remotely (fail
    // closed). Not feature-gated: ax-knowledge is in every build, off at run
    // time. Over REST through the generic route (OD-30 answer 1).
    cap(
        "ax_learned_memory",
        Unlisted,
        RemoteTier::Admin,
        ClientScope::PerAction {
            read: "memory:read",
            write: "memory:write",
        },
        PerAction("learned_memory_admin"),
    )
    .with_native("learned-memory")
    .with_actions(actions::LEARNED_MEMORY_ACTIONS)
    .with_errors(&[ErrorCode::Conflict]),
    // AX Admin's log and governance view (P13 plan decisions 5 and 6, OD-35
    // answer 3): read-only, the admin grant for every action, last of the
    // admin tier so the remote `tools/list` order of the others is kept.
    // Remote MCP, `ax admin` and REST by the generic route; not on the local
    // stdio MCP server (`ADMIN_LOCAL_MCP_EXCEPTION`), so not `ax tool`.
    cap("ax_admin", Unlisted, RemoteTier::Admin, ADMIN, Never)
        .with_native("admin")
        .with_actions(actions::ADMIN_ACTIONS)
        .without_local_mcp(),
    // Remote-only tools with their own `definition()`.
    cap(
        "ax_access",
        Unlisted,
        RemoteOnly("access_actor"),
        OWN,
        Always,
    ),
    // Merge of main f0748efa: the machine's global policy level, decided
    // by `global_policy_actor`.
    cap(
        "ax_global_policy",
        Unlisted,
        RemoteOnly("global_policy_actor"),
        OWN,
        Always,
    ),
    cap(
        "ax_api_keys",
        Unlisted,
        RemoteOnly("api_keys_caller"),
        OWN,
        Always,
    ),
    cap(
        "ax_replication",
        Unlisted,
        RemoteOnly("replication_caller"),
        OWN,
        Always,
    )
    .with_feature("replication"),
    cap(
        "ax_knowledge_export",
        Unlisted,
        RemoteOnly("knowledge_export_allowed"),
        OWN,
        Always,
    ),
    cap(
        "ax_plugins",
        Unlisted,
        RemoteOnly("plugins_allowed"),
        OWN,
        Always,
    ),
    cap(
        "ax_sign_ins",
        Unlisted,
        RemoteOnly("sign_ins_store"),
        OWN,
        Always,
    ),
    cap(
        "ax_orchestration",
        Unlisted,
        RemoteOnly("orchestration_allowed"),
        OWN,
        Always,
    )
    // Agent orchestration (SPEC-12 V8): only in a build with the
    // `orchestration` feature of ax-mcp (on by default and in the headless
    // build).
    .with_feature("orchestration"),
    cap(
        "ax_vault_folders",
        Unlisted,
        RemoteOnly("vault_folders_allowed"),
        OWN,
        Always,
    ),
    cap(
        "ax_server",
        Unlisted,
        RemoteOnly("server_stop_allowed"),
        OWN,
        Always,
    ),
    cap(
        "ax_login",
        Unlisted,
        RemoteOnly("server_stop_allowed"),
        OWN,
        Always,
    ),
    cap(
        "ax_policy_review",
        Unlisted,
        RemoteOnly("policy_review_allowed"),
        OWN,
        Always,
    ),
    cap(
        "ax_policy_pack",
        Unlisted,
        RemoteOnly("policy_review_allowed"),
        OWN,
        Always,
    ),
    cap(
        "ax_policy_share",
        Unlisted,
        RemoteOnly("policy_review_allowed"),
        OWN,
        Always,
    ),
    // Local only: refused by the remote server. The write flags of these are
    // informative; no gate reads them yet.
    cap(
        "ax_lsp",
        GatedByDesign,
        NotRemote,
        LOCAL,
        PerAction("lsp_enrich"),
    )
    .by_policy()
    .with_native("lsp"),
    cap("ax_ship", GatedByDesign, NotRemote, LOCAL, Always)
        .by_policy()
        .with_native("ship"),
    cap("ax_diagnostics", GatedByDesign, NotRemote, LOCAL, Never).by_policy(),
    cap("ax_spec_create", Unlisted, NotRemote, LOCAL, Always).with_native("spec-create"),
    cap("ax_spec_plan", Unlisted, NotRemote, LOCAL, Always)
        .with_native("spec-plan")
        .with_errors(&[ErrorCode::Conflict]),
    cap("ax_spec_revise", Unlisted, NotRemote, LOCAL, Always)
        .with_native("spec-revise")
        .with_errors(&[ErrorCode::Conflict]),
    cap("ax_spec_amend", Unlisted, NotRemote, LOCAL, Always)
        .with_native("spec-amend")
        .with_errors(&[ErrorCode::Conflict]),
    cap("ax_spec_link", Unlisted, NotRemote, LOCAL, Always).with_native("spec-link"),
    cap("ax_spec_select", Unlisted, NotRemote, LOCAL, Always).with_native("spec-select"),
    cap("ax_spec_compare", Unlisted, NotRemote, LOCAL, Never).with_native("spec-compare"),
    cap("ax_spec_tree", Unlisted, NotRemote, LOCAL, Never).with_native("spec-tree"),
    cap("ax_spec_provenance", Unlisted, NotRemote, LOCAL, Never).with_native("spec-provenance"),
    cap("ax_spec_approve", Unlisted, NotRemote, LOCAL, Always).with_native("spec-approve"),
    cap("ax_spec_flag", Unlisted, NotRemote, LOCAL, Always).with_native("spec-flag"),
    cap("ax_spec_review", Unlisted, NotRemote, LOCAL, Never).with_native("spec-review"),
    cap("ax_spec_policy", Unlisted, NotRemote, LOCAL, Always).with_native("spec-policy"),
    cap("ax_spec_compatibility", Unlisted, NotRemote, LOCAL, Never)
        .with_native("spec-compatibility"),
    cap("ax_neural_benchmark", Core, NotRemote, LOCAL, Never).with_native("neural benchmark"),
    cap("ax_neural_benchmark_abc", Unlisted, NotRemote, LOCAL, Never)
        .with_native("neural benchmark-abc"),
    cap("ax_neural_embed_bakeoff", Unlisted, NotRemote, LOCAL, Never)
        .with_native("neural embed-bakeoff"),
    cap("ax_neural_agent_eval", Unlisted, NotRemote, LOCAL, Never).with_native("neural agent-eval"),
    cap("ax_neural_graph", Unlisted, NotRemote, LOCAL, Never).with_native("neural graph"),
    cap("ax_neural_evaluate", Unlisted, NotRemote, LOCAL, Always).with_native("neural evaluate"),
    cap("ax_neural_feedback", Unlisted, NotRemote, LOCAL, Always).with_native("neural feedback"),
    cap("ax_neural_learn", Unlisted, NotRemote, LOCAL, Always).with_native("neural learn"),
    cap("ax_neural_register", Unlisted, NotRemote, LOCAL, Always).with_native("neural register"),
    cap("ax_neural_promote", Unlisted, NotRemote, LOCAL, Always).with_native("neural promote"),
    cap("ax_neural_rollback", Unlisted, NotRemote, LOCAL, Always).with_native("neural rollback"),
    cap("ax_neural_share", Unlisted, NotRemote, LOCAL, Always).with_native("neural share"),
];

/// The `ax_answer` actions that need the admin grant remotely (OD-40):
/// `backend` chooses the answer CLI of this machine for every project on
/// it, and `test` runs a vendor CLI on the server.
pub const ANSWER_REMOTE_ADMIN_ACTIONS: &[&str] = &["backend", "test"];

/// Whether a remote call of `action` of tool `id` needs the admin grant
/// although the tool's tier does not ([`Capability::remote_admin_actions`],
/// OD-40). A call without an action is the tool's default action, never one
/// of these. The remote gates (`tool_permitted`, the admin path of
/// `ax_mcp::remote::server`) and discovery read this one list.
pub fn remote_admin_action(id: &str, action: Option<&str>) -> bool {
    match (get(id), action) {
        (Some(cap), Some(action)) => cap.remote_admin_actions.contains(&action),
        _ => false,
    }
}

/// The entry of one tool.
pub fn get(id: &str) -> Option<&'static Capability> {
    CAPABILITIES.iter().find(|c| c.id == id)
}

/// Tool ids of one discovery tier, in registry order.
pub fn ids_with_discovery(discovery: Discovery) -> impl Iterator<Item = &'static str> {
    CAPABILITIES
        .iter()
        .filter(move |c| c.discovery == discovery)
        .map(|c| c.id)
}

/// Tool ids named by shipped policy, in registry order.
pub fn policy_referenced_ids() -> impl Iterator<Item = &'static str> {
    CAPABILITIES
        .iter()
        .filter(|c| c.policy_referenced)
        .map(|c| c.id)
}

/// Whether `id` is registered with exactly this remote tier.
pub fn in_remote_tier(id: &str, tier: RemoteTier) -> bool {
    get(id).is_some_and(|c| c.remote == tier)
}

/// Tool ids whose remote tier satisfies `pred`, in registry order.
pub fn ids_in_remote_tier(pred: fn(RemoteTier) -> bool) -> impl Iterator<Item = &'static str> {
    CAPABILITIES
        .iter()
        .filter(move |c| pred(c.remote))
        .map(|c| c.id)
}

/// Remote context tier (old `CONTEXT_TOOLS`).
pub fn is_remote_context(id: &str) -> bool {
    in_remote_tier(id, RemoteTier::Context)
}

/// Remote write tier (old `WRITE_TOOLS`).
pub fn is_remote_write(id: &str) -> bool {
    in_remote_tier(id, RemoteTier::Write)
}

/// Remote admin tier (old `ADMIN_TOOLS`).
pub fn is_remote_admin(id: &str) -> bool {
    get(id).is_some_and(|c| c.remote.is_admin())
}

/// Admin tools that change the project (old `ADMIN_MUTATING_TOOLS`).
pub fn is_remote_admin_mutating(id: &str) -> bool {
    in_remote_tier(id, RemoteTier::AdminMutating)
}

/// Stable error codes (ADR-002), with their MCP, HTTP and CLI mappings.
///
/// | Code | `as_str` | HTTP | CLI exit |
/// |---|---|---|---|
/// | `Unsupported` | `unsupported` | 501 | 3 |
/// | `Disabled` | `disabled` | 503 | 4 |
/// | `Unavailable` | `unavailable` | 503 | 5 |
/// | `Unauthenticated` | `unauthenticated` | 401 | 6 |
/// | `Unauthorised` | `unauthorised` | 403 | 7 |
/// | `Prohibited` | `prohibited` | 403 | 8 |
/// | `Invalid` | `invalid` | 400 | 9 |
/// | `Conflict` | `conflict` | 409 | 10 |
/// | `TimeoutUncertain` | `timeout_uncertain` | 504 | 11 |
/// | `Internal` | `internal` | 500 | 1 |
///
/// CLI exit codes 0, 1 and 2 keep their meaning: 0 success, 1 generic
/// failure (which [`ErrorCode::Internal`] keeps), 2 a usage error (clap) or a
/// gate that found critical issues (`ax mcp audit`). No code maps to 0 or 2;
/// the new states are additive from 3. Where the cause is known, the CLI
/// exits with these codes, MCP error data carries the code, and the REST
/// intelligence route uses the HTTP status for a code outside its
/// compatibility table (P04-R02); other errors keep their text and exit 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// The operation does not exist in this build or version.
    Unsupported,
    /// The feature exists but is switched off.
    Disabled,
    /// A dependency (provider, store, network) cannot serve the call now.
    Unavailable,
    /// No valid credential.
    Unauthenticated,
    /// A valid credential without the grant or scope for this call.
    Unauthorised,
    /// Refused by policy, whoever asks (budget, blocked secret, escalation).
    Prohibited,
    /// The arguments or configuration are wrong.
    Invalid,
    /// The call conflicts with the current state.
    Conflict,
    /// Timed out or cancelled; whether it took effect is not known.
    TimeoutUncertain,
    /// A fault in ax itself.
    Internal,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 10] = [
        ErrorCode::Unsupported,
        ErrorCode::Disabled,
        ErrorCode::Unavailable,
        ErrorCode::Unauthenticated,
        ErrorCode::Unauthorised,
        ErrorCode::Prohibited,
        ErrorCode::Invalid,
        ErrorCode::Conflict,
        ErrorCode::TimeoutUncertain,
        ErrorCode::Internal,
    ];

    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Disabled => "disabled",
            Self::Unavailable => "unavailable",
            Self::Unauthenticated => "unauthenticated",
            Self::Unauthorised => "unauthorised",
            Self::Prohibited => "prohibited",
            Self::Invalid => "invalid",
            Self::Conflict => "conflict",
            Self::TimeoutUncertain => "timeout_uncertain",
            Self::Internal => "internal",
        }
    }

    pub const fn http_status(self) -> u16 {
        match self {
            Self::Unsupported => 501,
            Self::Disabled => 503,
            Self::Unavailable => 503,
            Self::Unauthenticated => 401,
            Self::Unauthorised => 403,
            Self::Prohibited => 403,
            Self::Invalid => 400,
            Self::Conflict => 409,
            Self::TimeoutUncertain => 504,
            Self::Internal => 500,
        }
    }

    pub const fn cli_exit_code(self) -> i32 {
        match self {
            Self::Unsupported => 3,
            Self::Disabled => 4,
            Self::Unavailable => 5,
            Self::Unauthenticated => 6,
            Self::Unauthorised => 7,
            Self::Prohibited => 8,
            Self::Invalid => 9,
            Self::Conflict => 10,
            Self::TimeoutUncertain => 11,
            Self::Internal => 1,
        }
    }

    /// The `data` of an MCP error: `{"code": "<as_str>"}`.
    pub fn mcp_error_data(self) -> Value {
        json!({ "code": self.as_str() })
    }

    pub fn parse(code: &str) -> Option<ErrorCode> {
        Self::ALL.into_iter().find(|c| c.as_str() == code)
    }

    /// The taxonomy code of an `ax_intelligence` error code
    /// (`IntelligenceError::code()`). `None` for a string it does not know.
    pub fn from_intelligence_code(code: &str) -> Option<ErrorCode> {
        Some(match code {
            "disabled" => Self::Disabled,
            "config_invalid" => Self::Invalid,
            "config_escalation" => Self::Prohibited,
            "unsupported_schema_version" => Self::Unsupported,
            "timeout" | "cancelled" => Self::TimeoutUncertain,
            "offline_mode" => Self::Prohibited,
            "permission_denied" => Self::Unauthorised,
            "provider_not_allowed" => Self::Prohibited,
            "auth_failed" | "credential_missing" => Self::Unauthenticated,
            "model_not_found" => Self::Invalid,
            "rate_limited" | "provider_unavailable" | "provider_overloaded" => Self::Unavailable,
            "request_rejected" | "too_large" => Self::Invalid,
            "malformed_response" | "storage" => Self::Internal,
            "budget_exceeded" | "price_unknown" => Self::Prohibited,
            "currency_rate_missing"
            | "credential_store_unavailable"
            | "no_provider"
            | "budget_coordination_unavailable" => Self::Unavailable,
            "credential_unsafe" | "blocked_secret" => Self::Prohibited,
            "not_implemented" => Self::Unsupported,
            _ => return None,
        })
    }

    /// The taxonomy code of a learned-memory error code
    /// (`ax_knowledge::KnowledgeError::code()`). There is no `not_found`
    /// code: an unknown record or conflict id is a wrong argument
    /// (`invalid`). Another run holding the project lock is `conflict`; a
    /// quota is a refusal by configuration (`prohibited`), and so is a
    /// revoked draft adapter (`revoked`, `ax_training::TrainingError`, P14
    /// decision 9). `None` for a string it does not know.
    pub fn from_knowledge_code(code: &str) -> Option<ErrorCode> {
        Some(match code {
            "prohibited" | "quota" | "revoked" => Self::Prohibited,
            "unauthorised" => Self::Unauthorised,
            "invalid" | "not_found" => Self::Invalid,
            "busy" => Self::Conflict,
            "storage" | "io" => Self::Internal,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_prefixed() {
        let mut seen = HashSet::new();
        for c in CAPABILITIES {
            assert!(c.id.starts_with("ax_"), "{}", c.id);
            assert!(seen.insert(c.id), "duplicate entry {}", c.id);
            assert_eq!(c.version, 1, "{}", c.id);
        }
    }

    #[test]
    fn policy_referenced_tools_are_core_or_gated() {
        for c in CAPABILITIES.iter().filter(|c| c.policy_referenced) {
            assert!(
                matches!(c.discovery, Discovery::Core | Discovery::GatedByDesign),
                "{} is named by policy but neither advertised nor knowingly gated",
                c.id
            );
        }
    }

    #[test]
    fn remote_only_tools_have_own_gate_and_no_cli_tool_path() {
        for c in CAPABILITIES {
            let remote_only = matches!(c.remote, RemoteTier::RemoteOnly(_));
            assert_eq!(
                remote_only,
                c.client_scope == ClientScope::OwnGate,
                "{}",
                c.id
            );
            if remote_only {
                assert!(!c.cli.tool, "{}", c.id);
            }
            assert_eq!(
                c.remote == RemoteTier::NotRemote,
                c.client_scope == ClientScope::NotRemote,
                "{}",
                c.id
            );
            if remote_only {
                assert_eq!(c.discovery, Discovery::Unlisted, "{}", c.id);
            }
            // Off the local pipeline without being remote-only: a stated
            // local-MCP exception on every action, and a native command.
            if !c.cli.tool && !remote_only {
                assert!(c.served_remotely(), "{}", c.id);
                assert!(c.cli.native.is_some(), "{}", c.id);
                assert!(!c.actions.is_empty(), "{}", c.id);
                for a in c.actions {
                    assert_eq!(
                        a.exception,
                        Some(ADMIN_LOCAL_MCP_EXCEPTION),
                        "{}.{}",
                        c.id,
                        a.name
                    );
                }
            }
        }
        let off_local: Vec<&str> = CAPABILITIES
            .iter()
            .filter(|c| !c.cli.tool && !matches!(c.remote, RemoteTier::RemoteOnly(_)))
            .map(|c| c.id)
            .collect();
        assert_eq!(off_local, ["ax_admin"]);
    }

    #[test]
    fn intelligence_client_scope_is_explicitly_admin() {
        let c = get("ax_intelligence").expect("registered");
        assert_eq!(c.client_scope, ClientScope::AdminGrant);
        assert_eq!(c.remote, RemoteTier::AdminMutating);
        assert_eq!(c.feature, Some("intelligence"));
        assert_eq!(c.client_scope_for(false), Some(ADMIN_GRANT_CLIENT_PRECHECK));
        assert_eq!(c.client_scope_for(true), Some(ADMIN_GRANT_CLIENT_PRECHECK));
    }

    /// OD-40: `ax_answer` stays in the context tier, but `backend` and
    /// `test` need the admin grant remotely; its other actions do not.
    #[test]
    fn answer_backend_and_test_need_the_admin_grant_remotely() {
        let c = get("ax_answer").expect("registered");
        assert_eq!(c.remote, RemoteTier::Context);
        assert_eq!(c.remote_admin_actions, ["backend", "test"]);
        assert!(remote_admin_action("ax_answer", Some("backend")));
        assert!(remote_admin_action("ax_answer", Some("test")));
        for read in [
            "status", "start", "poll", "cancel", "choose", "jobs", "warm", "terms", "code",
            "backends",
        ] {
            assert!(!remote_admin_action("ax_answer", Some(read)), "{read}");
        }
        assert!(!remote_admin_action("ax_answer", None));
        assert!(!remote_admin_action("ax_unknown", Some("backend")));
        // Only a tool below the admin tiers lists such actions; each is a
        // name, once, and not an action its table opens to a lower grant.
        for c in CAPABILITIES {
            if c.remote_admin_actions.is_empty() {
                continue;
            }
            assert!(c.served_remotely(), "{}", c.id);
            assert!(!c.remote.is_admin(), "{}", c.id);
            let mut seen = HashSet::new();
            for action in c.remote_admin_actions {
                assert!(!action.trim().is_empty(), "{}", c.id);
                assert!(seen.insert(*action), "{}: {action} twice", c.id);
                if let Some(spec) = c.action(action) {
                    assert_eq!(spec.remote, RemoteGrant::Admin, "{}.{action}", c.id);
                }
            }
        }
        let with_admin_actions: Vec<&str> = CAPABILITIES
            .iter()
            .filter(|c| !c.remote_admin_actions.is_empty())
            .map(|c| c.id)
            .collect();
        assert_eq!(with_admin_actions, ["ax_answer"]);
    }

    #[test]
    fn idempotent_follows_writes() {
        for c in CAPABILITIES {
            assert_eq!(
                c.idempotent,
                c.action_writes == ActionWrites::Never,
                "{}",
                c.id
            );
        }
    }

    #[test]
    fn error_codes_are_distinct_and_match_the_documented_table() {
        let table: [(ErrorCode, &str, u16, i32); 10] = [
            (ErrorCode::Unsupported, "unsupported", 501, 3),
            (ErrorCode::Disabled, "disabled", 503, 4),
            (ErrorCode::Unavailable, "unavailable", 503, 5),
            (ErrorCode::Unauthenticated, "unauthenticated", 401, 6),
            (ErrorCode::Unauthorised, "unauthorised", 403, 7),
            (ErrorCode::Prohibited, "prohibited", 403, 8),
            (ErrorCode::Invalid, "invalid", 400, 9),
            (ErrorCode::Conflict, "conflict", 409, 10),
            (ErrorCode::TimeoutUncertain, "timeout_uncertain", 504, 11),
            (ErrorCode::Internal, "internal", 500, 1),
        ];
        assert_eq!(table.len(), ErrorCode::ALL.len());
        let mut names = HashSet::new();
        let mut exits = HashSet::new();
        for (code, name, http, exit) in table {
            assert!(ErrorCode::ALL.contains(&code));
            assert_eq!(code.as_str(), name);
            assert_eq!(code.http_status(), http, "{name}");
            assert_eq!(code.cli_exit_code(), exit, "{name}");
            assert_eq!(code.mcp_error_data(), json!({ "code": name }));
            assert_eq!(ErrorCode::parse(name), Some(code));
            assert!(names.insert(name), "duplicate code {name}");
            assert!(exits.insert(exit), "duplicate exit code {exit}");
            assert_ne!(exit, 0, "{name} must not exit with success");
            assert_ne!(exit, 2, "{name} must not reuse the usage exit code");
        }
        assert_eq!(ErrorCode::Internal.cli_exit_code(), 1);
    }

    #[test]
    fn intelligence_codes_map_into_the_taxonomy() {
        for code in [
            "disabled",
            "config_invalid",
            "config_escalation",
            "unsupported_schema_version",
            "timeout",
            "cancelled",
            "offline_mode",
            "permission_denied",
            "provider_not_allowed",
            "auth_failed",
            "model_not_found",
            "rate_limited",
            "provider_unavailable",
            "provider_overloaded",
            "request_rejected",
            "malformed_response",
            "budget_exceeded",
            "price_unknown",
            "currency_rate_missing",
            "credential_store_unavailable",
            "credential_missing",
            "credential_unsafe",
            "blocked_secret",
            "too_large",
            "no_provider",
            "budget_coordination_unavailable",
            "storage",
            "not_implemented",
        ] {
            assert!(
                ErrorCode::from_intelligence_code(code).is_some(),
                "{code} has no taxonomy code"
            );
        }
        assert_eq!(ErrorCode::from_intelligence_code("no_such_code"), None);
    }

    #[test]
    fn knowledge_codes_map_into_the_taxonomy() {
        for (code, expected) in [
            ("prohibited", ErrorCode::Prohibited),
            ("unauthorised", ErrorCode::Unauthorised),
            ("invalid", ErrorCode::Invalid),
            ("not_found", ErrorCode::Invalid),
            ("busy", ErrorCode::Conflict),
            ("quota", ErrorCode::Prohibited),
            ("revoked", ErrorCode::Prohibited),
            ("storage", ErrorCode::Internal),
            ("io", ErrorCode::Internal),
        ] {
            assert_eq!(
                ErrorCode::from_knowledge_code(code),
                Some(expected),
                "{code}"
            );
        }
        assert_eq!(ErrorCode::from_knowledge_code("no_such_code"), None);
    }

    #[test]
    fn learned_memory_is_unlisted_admin_with_per_action_reads() {
        let c = get("ax_learned_memory").expect("registered");
        assert_eq!(c.discovery, Discovery::Unlisted);
        assert_eq!(c.remote, RemoteTier::Admin);
        assert_eq!(c.feature, None);
        assert_eq!(c.cli.native, Some("learned-memory"));
        assert_eq!(c.client_scope_for(false), Some("memory:read"));
        assert_eq!(c.client_scope_for(true), Some("memory:write"));
        assert!(!c.idempotent);
        // OD-30 answer 1: the generic REST route, no dedicated route and no
        // exception.
        assert_eq!(c.rest, None);
        assert_eq!(c.rest_exception, None);
        assert_eq!(
            rest_route(c).as_deref(),
            Some("/v1/projects/{project}/tools/ax_learned_memory")
        );
    }

    /// The 18 actions of the `ax_learned_memory` schema, in schema order; the
    /// read actions with any project grant are those of
    /// `ax_mcp::tools::LEARNED_MEMORY_READ_ACTIONS` (`list` from P13-R03 on).
    /// `affected` (P14) reads with the admin grant only.
    #[test]
    fn learned_memory_actions_match_the_schema_and_the_read_list() {
        let c = get("ax_learned_memory").expect("registered");
        let names: Vec<&str> = c.actions.iter().map(|a| a.name).collect();
        assert_eq!(
            names,
            [
                "status",
                "consolidate",
                "show",
                "conflicts",
                "resolve",
                "dataset_list",
                "dataset_show",
                "dataset_validate",
                "dataset_build",
                "hardware",
                "train",
                "train_status",
                "train_cancel",
                "evaluate",
                "feasibility",
                "list",
                "affected",
                "sweep",
            ]
        );
        // Reads with the admin grant: the ids of owner-only records would
        // disclose that they exist (P14 plan decision 4).
        let admin_reads = ["affected"];
        let reads = [
            "status",
            "show",
            "conflicts",
            "dataset_list",
            "dataset_show",
            "dataset_validate",
            "hardware",
            "train_status",
            "feasibility",
            "list",
        ];
        for a in c.actions {
            let read = reads.contains(&a.name);
            let admin_read = admin_reads.contains(&a.name);
            assert_eq!(
                a.writes == ActionWrites::Never,
                read || admin_read,
                "{}",
                a.name
            );
            let grant = if read {
                RemoteGrant::Read
            } else {
                RemoteGrant::Admin
            };
            assert_eq!(a.remote, grant, "{}", a.name);
            assert!(a.mcp, "{}", a.name);
            assert!(a.cli.is_some(), "{}", a.name);
        }
        let train = c.action("train").expect("train");
        assert_eq!(
            train.exception,
            Some(actions::ALLOW_UNSUPPORTED_HARDWARE_EXCEPTION)
        );
        assert_eq!(train.cli, Some("learned-memory train"));
        assert_eq!(
            c.action("train_status").and_then(|a| a.cli),
            Some("learned-memory train status")
        );
    }

    #[test]
    fn action_specs_are_consistent() {
        for c in CAPABILITIES {
            let mut seen = HashSet::new();
            for a in c.actions {
                assert!(seen.insert(a.name), "{}: action {} twice", c.id, a.name);
                assert!(
                    !matches!(a.writes, ActionWrites::PerAction(_)),
                    "{}.{}: an action decides its own writes",
                    c.id,
                    a.name
                );
                if a.writes == ActionWrites::Never {
                    assert!(a.idempotent, "{}.{}: a read is idempotent", c.id, a.name);
                }
                assert_eq!(a.writes_state(), a.writes != ActionWrites::Never);
                // A per-action CLI path is under the tool's native command.
                // A tool without one maps an action to another command
                // (`ax_seeding` `instructions`: `policy sync`): command words,
                // then flags.
                if let Some(path) = a.cli {
                    match c.cli.native {
                        Some(native) => assert!(
                            path == native || path.starts_with(&format!("{native} ")),
                            "{}.{}: `{path}` is not under `{native}`",
                            c.id,
                            a.name
                        ),
                        None => assert!(
                            command_words_then_flags(path),
                            "{}.{}: `{path}` is not command words and flags",
                            c.id,
                            a.name
                        ),
                    }
                }
                if let Some(reason) = a.exception {
                    assert!(!reason.trim().is_empty(), "{}.{}", c.id, a.name);
                }
                // The grant follows the tier.
                match c.remote {
                    RemoteTier::NotRemote => {
                        assert_eq!(a.remote, RemoteGrant::NotRemote, "{}.{}", c.id, a.name)
                    }
                    RemoteTier::Context => {
                        assert_eq!(a.remote, RemoteGrant::Read, "{}.{}", c.id, a.name)
                    }
                    _ => assert_ne!(a.remote, RemoteGrant::NotRemote, "{}.{}", c.id, a.name),
                }
                // An admin tool needs the admin grant for every action, but
                // where `tool_permitted` opens actions to other grants: the
                // learned-memory reads, and `ax_offline` status and import.
                if c.remote.is_admin() && c.id != "ax_learned_memory" && c.id != "ax_offline" {
                    assert_eq!(a.remote, RemoteGrant::Admin, "{}.{}", c.id, a.name);
                }
            }
            // Actions are tabled for a tool whose writes depend on the
            // action, or for a read-only tool whose actions all read
            // (`ax_admin`).
            if !c.actions.is_empty() {
                let all_read = c.actions.iter().all(|a| a.writes == ActionWrites::Never);
                assert!(
                    matches!(
                        c.action_writes,
                        ActionWrites::PerAction(_) | ActionWrites::ChatState
                    ) || (c.action_writes == ActionWrites::Never && all_read),
                    "{}: the tool's writes do not fit its action table",
                    c.id
                );
            }
        }
        for id in [
            "ax_learned_memory",
            "ax_offline",
            "ax_specs",
            "ax_session",
            "ax_sessions",
            "ax_seeding",
            "ax_admin",
        ] {
            assert!(
                !get(id).expect("registered").actions.is_empty(),
                "{id} has no action table"
            );
        }
        assert_eq!(get("ax_offline").unwrap().actions.len(), 14);
        assert_eq!(get("ax_specs").unwrap().actions.len(), 6);
        assert_eq!(get("ax_session").unwrap().actions.len(), 9);
        assert_eq!(get("ax_sessions").unwrap().actions.len(), 7);
        assert_eq!(get("ax_learned_memory").unwrap().actions.len(), 18);
        assert_eq!(get("ax_seeding").unwrap().actions.len(), 9);
        assert_eq!(get("ax_admin").unwrap().actions.len(), 2);
    }

    /// `policy sync --fix`: at least one command word (lowercase letters and
    /// `-`), then only flags.
    fn command_words_then_flags(path: &str) -> bool {
        let words: Vec<&str> = path.split(' ').collect();
        let commands = words.iter().take_while(|w| !w.starts_with('-')).count();
        commands > 0
            && words[..commands].iter().all(|word| {
                word.starts_with(|ch: char| ch.is_ascii_lowercase())
                    && word.chars().all(|ch| ch.is_ascii_lowercase() || ch == '-')
            })
            && words[commands..]
                .iter()
                .all(|flag| flag.starts_with("--") && flag.len() > 2)
    }

    #[test]
    fn native_paths_are_unique_command_words() {
        let mut seen = HashSet::new();
        for c in CAPABILITIES {
            let Some(native) = c.cli.native else {
                continue;
            };
            assert!(
                seen.insert(native),
                "`ax {native}` is the native of two tools"
            );
            assert!(!native.starts_with("ax "), "{}: `{native}`", c.id);
            for word in native.split(' ') {
                assert!(
                    !word.is_empty()
                        && word.starts_with(|ch: char| ch.is_ascii_lowercase())
                        && word
                            .chars()
                            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-'),
                    "{}: `{native}` is not a path of command words",
                    c.id
                );
            }
        }
        // P12 decision 1: the tools with a clap command of the same purpose.
        for (id, native) in [
            ("ax_node", "node"),
            ("ax_callers", "callers"),
            ("ax_callees", "callees"),
            ("ax_impact", "impact"),
            ("ax_context", "context"),
            ("ax_search", "query"),
            ("ax_memory_manage", "memory"),
            ("ax_cache_status", "cache status"),
            ("ax_rules", "policy match"),
            ("ax_skill", "policy skill"),
            ("ax_agents", "policy agents"),
            ("ax_guard", "policy guard"),
            ("ax_policy_capture", "policy capture"),
            ("ax_policy_index", "policy index"),
            ("ax_spec_create", "spec-create"),
            ("ax_spec_compatibility", "spec-compatibility"),
            ("ax_neural_status", "neural status"),
            ("ax_neural_model_list", "neural models"),
            ("ax_neural_model_status", "neural model-status"),
            ("ax_capabilities", "capabilities"),
            ("ax_admin", "admin"),
        ] {
            assert_eq!(get(id).and_then(|c| c.cli.native), Some(native), "{id}");
        }
        for c in CAPABILITIES {
            if c.id.starts_with("ax_spec_") || c.id.starts_with("ax_neural_") {
                assert!(c.cli.native.is_some(), "{}", c.id);
            }
        }
    }

    #[test]
    fn rest_route_is_dedicated_then_generic_then_none() {
        for c in CAPABILITIES {
            let route = rest_route(c);
            assert_eq!(route, c.rest_route(), "{}", c.id);
            match (c.rest, c.remote) {
                (Some(rest), _) => assert_eq!(route.as_deref(), Some(rest.path), "{}", c.id),
                (None, RemoteTier::NotRemote) => assert_eq!(route, None, "{}", c.id),
                (None, _) => assert_eq!(
                    route,
                    Some(format!("/v1/projects/{{project}}/tools/{}", c.id)),
                    "{}",
                    c.id
                ),
            }
            if c.remote == RemoteTier::NotRemote {
                assert!(!c.served_remotely());
                assert_eq!(route, None, "{}: a NotRemote tool has no REST route", c.id);
            }
        }
        assert_eq!(
            get("ax_intelligence").and_then(rest_route).as_deref(),
            Some("/v1/projects/{project}/intelligence/{action}")
        );
        assert_eq!(get("ax_lsp").and_then(rest_route), None);
        assert!(GENERIC_TOOL_ROUTE.starts_with("/v1/projects/{project}/"));
        assert!(CAPABILITIES_ROUTE.starts_with("/v1/projects/{project}/"));
        assert_eq!(OPENAPI_ROUTE, "/v1/openapi.json");
    }

    #[test]
    fn capabilities_is_unlisted_read_only_discovery() {
        let c = get("ax_capabilities").expect("registered");
        assert_eq!(c.discovery, Discovery::Unlisted);
        assert!(!c.policy_referenced);
        assert_eq!(c.remote, RemoteTier::Context);
        assert_eq!(c.client_scope, ClientScope::Fixed("context:read"));
        assert_eq!(c.action_writes, ActionWrites::Never);
        assert!(c.idempotent);
        assert_eq!(c.feature, None);
        assert!(c.cli.tool);
        assert_eq!(c.cli.native, Some("capabilities"));
        assert_eq!(rest_route(c).as_deref(), Some(CAPABILITIES_ROUTE));
        assert_eq!(c.rest.map(|r| r.methods), Some(&["GET"][..]));
        assert!(c.actions.is_empty());
    }

    #[test]
    fn no_entry_has_both_a_rest_mapping_and_a_rest_exception() {
        for c in CAPABILITIES {
            assert!(
                c.rest.is_none() || c.rest_exception.is_none(),
                "{}: a REST mapping and a REST exception",
                c.id
            );
            if let Some(reason) = c.rest_exception {
                assert!(!reason.trim().is_empty(), "{}: empty reason", c.id);
            }
        }
    }

    /// Replaces the old `REST_PARITY_REQUIRED` test: every operation of spec
    /// section 3 has, on every transport, a mapping to what exists or a
    /// stated exception.
    #[test]
    fn parity_matrix_maps_to_what_exists_or_states_why_not() {
        assert_eq!(PARITY_OPERATIONS.len(), 15);
        let mut ids = HashSet::new();
        for op in PARITY_OPERATIONS {
            assert!(ids.insert(op.id), "operation {} twice", op.id);
            assert!(!op.title.trim().is_empty(), "{}", op.id);
            assert_eq!(parity_operation(op.id), Some(op));
            for t in ParityTransport::ALL {
                let at = format!("{} over {}", op.id, t.as_str());
                match op.binding(t) {
                    ParityBinding::Mapped(mappings) => {
                        assert!(!mappings.is_empty(), "{at}: an empty mapping");
                        for m in mappings {
                            let c = get(m.capability).unwrap_or_else(|| {
                                panic!("{at}: {} is not registered", m.capability)
                            });
                            assert!(parity::in_parity_set(c.id), "{at}");
                            let action = m.action.map(|name| {
                                c.action(name).unwrap_or_else(|| {
                                    panic!("{at}: {} has no action {name}", c.id)
                                })
                            });
                            match t {
                                ParityTransport::Mcp => {
                                    assert!(action.is_none_or(|a| a.mcp), "{at}");
                                }
                                ParityTransport::Cli => {
                                    assert!(c.cli.tool || c.cli.native.is_some(), "{at}");
                                    assert!(action.is_none_or(|a| a.cli.is_some()), "{at}");
                                }
                                ParityTransport::Rest => {
                                    assert!(rest_route(c).is_some(), "{at}: no REST route");
                                    assert!(
                                        action.is_none_or(|a| a.remote != RemoteGrant::NotRemote),
                                        "{at}"
                                    );
                                }
                            }
                        }
                    }
                    ParityBinding::Command(paths) => {
                        assert_eq!(t, ParityTransport::Cli, "{at}: a command off the CLI");
                        assert!(!paths.is_empty(), "{at}");
                        for path in paths {
                            assert!(
                                !path.trim().is_empty() && !path.starts_with("ax "),
                                "{at}: `{path}`"
                            );
                        }
                    }
                    ParityBinding::Exception { reason } => {
                        assert!(
                            !reason.trim().is_empty(),
                            "{at}: an exception without a reason"
                        );
                    }
                }
            }
        }
        // P12 decision 2: explicit turns are a CLI command, an exception on
        // MCP and REST.
        let turns = parity_operation("turns").expect("turns");
        assert_eq!(turns.mcp.exception(), Some(parity::TURN_EXCEPTION));
        assert_eq!(turns.rest.exception(), Some(parity::TURN_EXCEPTION));
        assert!(matches!(turns.cli, ParityBinding::Command(_)));
        // OD-30 answer 1: Learned Memory is mapped on REST, by the generic route.
        let learned = parity_operation("learned_memory").expect("learned memory");
        assert_eq!(
            learned.rest.mappings(),
            &[ParityMapping {
                capability: "ax_learned_memory",
                action: None,
            }]
        );
        assert!(!parity::in_parity_set("ax_lsp"));
    }

    #[test]
    fn deferred_operations_are_records_not_actions() {
        let mut seen = HashSet::new();
        for d in DEFERRED_OPERATIONS {
            assert!(
                seen.insert((d.capability, d.action)),
                "{}.{} twice",
                d.capability,
                d.action
            );
            let c = get(d.capability).unwrap_or_else(|| panic!("{} not registered", d.capability));
            assert!(
                !d.step.trim().is_empty() && !d.reason.trim().is_empty(),
                "{}",
                d.action
            );
            assert!(!d.proposed_cli.starts_with("ax "), "{}", d.action);
            assert!(d.message().contains(d.reason), "{}", d.action);
            // Never an action of its tool (another tool may have an action of
            // the same name, such as `ax_offline` `doctor`), and never a
            // native path or an action's CLI path.
            assert!(
                c.action(d.action).is_none(),
                "{}.{} is deferred and an action",
                c.id,
                d.action
            );
            for other in CAPABILITIES {
                assert_ne!(other.cli.native, Some(d.proposed_cli), "{}", d.action);
                for a in other.actions {
                    assert_ne!(a.cli, Some(d.proposed_cli), "{}", d.action);
                }
            }
            assert_eq!(deferred::deferred_by_cli(d.proposed_cli), Some(d));
        }
        for (name, step) in [
            ("models_list", "P09"),
            ("models_activate", "P09"),
            ("models_rollback", "P09"),
            ("query", "P10"),
            ("benchmark", "P15"),
            ("enable", "P13.A"),
            ("disable", "P13.A"),
        ] {
            let d = deferred_learned_memory_action(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(d.step, step, "{name}");
            assert!(is_deferred_learned_memory_action(name));
        }
        for name in ["models_list", "query", "benchmark"] {
            assert_eq!(
                deferred_learned_memory_action(name).map(|d| d.reason),
                Some(deferred::FEASIBILITY_NOT_MEASURED)
            );
        }
        assert!(!is_deferred_learned_memory_action("status"));
        assert!(!is_deferred_learned_memory_action("train"));
        assert_eq!(deferred::DEFERRED_ERROR, ErrorCode::Unsupported);
    }

    /// P12-SV-F02: `doctor` is not deferred to a step; it is unsupported,
    /// with its reason, and still answers `unsupported` on every transport.
    #[test]
    fn doctor_is_unsupported_not_deferred() {
        assert!(deferred_learned_memory_action("doctor").is_none());
        assert!(!DEFERRED_OPERATIONS.iter().any(|d| d.action == "doctor"));
        let doctor = unsupported_operation("ax_learned_memory", "doctor").expect("doctor");
        assert_eq!(doctor.reason, deferred::DOCTOR_REASON);
        assert_eq!(
            refused_learned_memory_action("doctor"),
            Some(doctor.message())
        );
        assert!(is_refused_learned_memory_action("doctor"));
        assert_eq!(
            refused_by_cli("learned-memory doctor"),
            Some(doctor.message())
        );
        assert!(deferred::is_refused_message(&doctor.message()));
        for u in UNSUPPORTED_OPERATIONS {
            let c = get(u.capability).unwrap_or_else(|| panic!("{} not registered", u.capability));
            assert!(c.action(u.action).is_none(), "{}", u.action);
            assert!(deferred(u.capability, u.action).is_none(), "{}", u.action);
            assert!(u.message().contains(u.reason), "{}", u.action);
            assert!(!u.proposed_cli.starts_with("ax "), "{}", u.action);
        }
        // A deferred operation is refused through the same lookups.
        for d in DEFERRED_OPERATIONS {
            assert_eq!(refused_operation(d.capability, d.action), Some(d.message()));
            assert_eq!(refused_by_cli(d.proposed_cli), Some(d.message()));
            assert!(deferred::is_refused_message(&d.message()));
        }
        assert_eq!(refused_learned_memory_action("status"), None);
        assert_eq!(refused_by_cli("learned-memory status"), None);
    }

    /// P13 plan decision 5 (OD-35 answer 3): `ax_admin` is unlisted, in the
    /// admin tier, read-only for every action, served remotely (remote MCP
    /// and REST by the generic route), and reached on the CLI by `ax admin`
    /// only: the local stdio MCP server does not serve it, a stated
    /// exception on each action.
    #[test]
    fn ax_admin_is_admin_tier_read_only_and_remote_served() {
        let c = get("ax_admin").expect("registered");
        assert_eq!(c.discovery, Discovery::Unlisted);
        assert!(!c.policy_referenced);
        assert_eq!(c.remote, RemoteTier::Admin);
        assert!(is_remote_admin("ax_admin"));
        assert!(!is_remote_admin_mutating("ax_admin"));
        assert_eq!(c.client_scope, ClientScope::AdminGrant);
        assert_eq!(c.client_scope_for(false), Some(ADMIN_GRANT_CLIENT_PRECHECK));
        assert_eq!(c.action_writes, ActionWrites::Never);
        assert!(c.idempotent);
        assert_eq!(c.feature, None);
        assert!(c.errors.is_empty());
        // Remote MCP, and REST by the generic route.
        assert!(c.served_remotely());
        assert_eq!(c.rest, None);
        assert_eq!(c.rest_exception, None);
        assert_eq!(
            rest_route(c).as_deref(),
            Some("/v1/projects/{project}/tools/ax_admin")
        );
        // The CLI: `ax admin`, not `ax tool ax_admin`.
        assert!(!c.cli.tool);
        assert_eq!(c.cli.native, Some("admin"));
        let names: Vec<&str> = c.actions.iter().map(|a| a.name).collect();
        assert_eq!(names, ["log", "governance"]);
        for a in c.actions {
            assert_eq!(a.writes, ActionWrites::Never, "{}", a.name);
            assert!(!a.writes_state(), "{}", a.name);
            assert!(a.idempotent, "{}", a.name);
            assert_eq!(a.remote, RemoteGrant::Admin, "{}", a.name);
            assert!(a.mcp, "{}: the remote MCP schema lists it", a.name);
            assert_eq!(a.exception, Some(ADMIN_LOCAL_MCP_EXCEPTION), "{}", a.name);
        }
        assert_eq!(c.action("log").and_then(|a| a.cli), Some("admin log"));
        assert_eq!(
            c.action("governance").and_then(|a| a.cli),
            Some("admin governance")
        );
        // Not in the section 3 parity set, and no deferred operation.
        assert!(!parity::in_parity_set("ax_admin"));
        assert!(!DEFERRED_OPERATIONS
            .iter()
            .any(|d| d.capability == "ax_admin"));
        // Last of the admin tier: the remote `tools/list` keeps the order of
        // the others.
        assert_eq!(
            ids_in_remote_tier(RemoteTier::is_admin).last(),
            Some("ax_admin")
        );
    }

    #[test]
    fn per_capability_errors_extend_the_common_set() {
        for c in CAPABILITIES {
            let mut seen = HashSet::new();
            for code in c.errors {
                assert!(
                    !COMMON_ERRORS.contains(code),
                    "{}: {} is in the common set",
                    c.id,
                    code.as_str()
                );
                assert!(seen.insert(*code), "{}: {} twice", c.id, code.as_str());
            }
            let all = c.all_errors();
            assert_eq!(all.len(), COMMON_ERRORS.len() + c.errors.len(), "{}", c.id);
        }
        let mut common = HashSet::new();
        for code in COMMON_ERRORS {
            assert!(common.insert(*code), "{} twice", code.as_str());
        }
        // What `error_code_for` returns beyond the common set.
        assert_eq!(
            get("ax_learned_memory").unwrap().errors,
            &[ErrorCode::Conflict]
        );
        assert_eq!(get("ax_remember").unwrap().errors, &[ErrorCode::Conflict]);
        assert_eq!(get("ax_offline").unwrap().errors, &[ErrorCode::Disabled]);
        assert_eq!(
            get("ax_intelligence").unwrap().errors,
            &[ErrorCode::Disabled]
        );
        for id in ["ax_spec_plan", "ax_spec_revise", "ax_spec_amend"] {
            assert_eq!(get(id).unwrap().errors, &[ErrorCode::Conflict], "{id}");
        }
        for code in ErrorCode::ALL {
            assert!(
                COMMON_ERRORS.contains(&code)
                    || matches!(code, ErrorCode::Disabled | ErrorCode::Conflict),
                "{} is neither common nor per tool",
                code.as_str()
            );
        }
    }
}

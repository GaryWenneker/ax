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

use serde_json::{json, Value};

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
    /// `ax tool <id>` calls it (every tool of the local MCP pipeline).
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
    pub rest: Option<RestMapping>,
    /// Why the tool has no dedicated REST route, when that is a stated
    /// exception to the parity rule of AX-SPEC-INTELLIGENCE-001 section 0.1
    /// ("MCP/CLI/REST mappings or explicitly justified exceptions"). A tool
    /// has a [`RestMapping`] or a reason here, never both; see
    /// [`REST_PARITY_REQUIRED`].
    pub rest_exception: Option<&'static str>,
    /// A repeat call with the same arguments has the same effect.
    pub idempotent: bool,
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

    const fn with_rest_exception(self, reason: &'static str) -> Self {
        Capability {
            rest_exception: Some(reason),
            ..self
        }
    }

    /// The client scope this call needs, given the result of the tool's
    /// action classifier.
    pub const fn client_scope_for(&self, writes: bool) -> Option<&'static str> {
        self.client_scope.required(writes)
    }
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

/// Why `ax_learned_memory` has no dedicated REST route (P06-R06-F04).
pub const LEARNED_MEMORY_REST_EXCEPTION: &str = "no dedicated REST route yet: over REST, call the tool through the remote MCP route (`POST /projects/{project}/mcp`, `tools/call`) with the same actions and grants; a dedicated route is deferred to P12 (complete MCP, CLI and REST integration)";

/// The tools that fall under the parity rule of AX-SPEC-INTELLIGENCE-001
/// section 0.1: each must have a REST mapping or a stated
/// [`Capability::rest_exception`]. A new operation of that spec is added
/// here when it is registered.
pub const REST_PARITY_REQUIRED: &[&str] = &["ax_intelligence", "ax_learned_memory"];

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
    cap("ax_rules", Core, RemoteTier::Context, SHARE_READ, Never).by_policy(),
    cap("ax_skill", Core, RemoteTier::Context, SHARE_READ, Never).by_policy(),
    cap(
        "ax_agents",
        Unlisted,
        RemoteTier::Context,
        SHARE_READ,
        Never,
    ),
    cap("ax_guard", Core, RemoteTier::Context, SHARE_READ, Never).by_policy(),
    cap("ax_explore", Core, RemoteTier::Context, CONTEXT_READ, Never)
        .by_policy()
        .with_native("explore"),
    cap("ax_search", Core, RemoteTier::Context, CONTEXT_READ, Never).by_policy(),
    cap("ax_node", Core, RemoteTier::Context, CONTEXT_READ, Never).by_policy(),
    cap("ax_callers", Core, RemoteTier::Context, CONTEXT_READ, Never).by_policy(),
    cap("ax_callees", Core, RemoteTier::Context, CONTEXT_READ, Never).by_policy(),
    cap("ax_impact", Core, RemoteTier::Context, CONTEXT_READ, Never).by_policy(),
    cap("ax_path", Core, RemoteTier::Context, CONTEXT_READ, Never).with_native("path"),
    cap("ax_cycles", Core, RemoteTier::Context, CONTEXT_READ, Never).with_native("cycles"),
    cap("ax_api", Core, RemoteTier::Context, CONTEXT_READ, Never).with_native("api"),
    cap("ax_context", Core, RemoteTier::Context, CONTEXT_READ, Never).by_policy(),
    cap(
        "ax_session",
        Core,
        RemoteTier::Context,
        CONTEXT_READ,
        ChatState,
    )
    .by_policy()
    .with_native("session"),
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
    cap("ax_expand", Core, RemoteTier::Context, CONTEXT_READ, Never),
    cap(
        "ax_stash",
        Core,
        RemoteTier::Context,
        CONTEXT_READ,
        ChatState,
    ),
    cap(
        "ax_cache_status",
        Core,
        RemoteTier::Context,
        CONTEXT_READ,
        Never,
    ),
    cap(
        "ax_policy_capture",
        Core,
        RemoteTier::Context,
        SHARE_RW,
        PerAction("policy_capture_save"),
    )
    .by_policy(),
    // Remote write tier.
    cap(
        "ax_remember",
        Core,
        RemoteTier::Write,
        ClientScope::Fixed("memory:write"),
        Always,
    )
    .by_policy()
    .with_native("remember"),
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
    ),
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
    .by_policy(),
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
    .with_native("offline"),
    cap(
        "ax_optimization_advice",
        Core,
        RemoteTier::Admin,
        ADMIN,
        Never,
    ),
    cap("ax_logs", Unlisted, RemoteTier::Admin, ADMIN, Never),
    cap(
        "ax_policy_manage",
        Unlisted,
        AdminMutating,
        SHARE_RW,
        PerAction("policy_manage_not_get"),
    ),
    cap(
        "ax_seeding",
        Unlisted,
        AdminMutating,
        SHARE_RW,
        PerAction("seeding_writes"),
    ),
    cap(
        "ax_sessions",
        Unlisted,
        RemoteTier::Admin,
        ADMIN,
        PerAction("sessions_end_resume_repair"),
    )
    .with_native("sessions"),
    cap(
        "ax_specs",
        Unlisted,
        AdminMutating,
        SHARE_RW,
        PerAction("specs_writes"),
    )
    .with_native("specs"),
    cap(
        "ax_settings",
        Unlisted,
        RemoteTier::Admin,
        ADMIN,
        PerAction("settings_set"),
    )
    .with_native("settings"),
    cap("ax_neural_status", Core, RemoteTier::Admin, ADMIN, Never),
    cap(
        "ax_intelligence",
        Unlisted,
        AdminMutating,
        ADMIN,
        PerAction("intelligence_writes"),
    )
    .with_feature("intelligence")
    .with_native("intelligence")
    .with_rest(INTELLIGENCE_REST),
    // Learned memory (AX-SPEC-INTELLIGENCE-001 P06, P07): status, show,
    // conflicts, dataset_list, dataset_show and dataset_validate read with
    // any project grant (the context tier, through `tool_permitted`);
    // consolidate, resolve and dataset_build need the admin grant. A call
    // without a read action counts as admin remotely (fail closed). Not
    // feature-gated: ax-knowledge is in every build, off at run time.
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
    .with_rest_exception(LEARNED_MEMORY_REST_EXCEPTION),
    // Remote-only tools with their own `definition()`.
    cap(
        "ax_access",
        Unlisted,
        RemoteOnly("access_actor"),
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
    ),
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
    cap("ax_spec_create", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_spec_plan", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_spec_revise", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_spec_amend", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_spec_link", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_spec_select", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_spec_compare", Unlisted, NotRemote, LOCAL, Never),
    cap("ax_spec_tree", Unlisted, NotRemote, LOCAL, Never),
    cap("ax_spec_provenance", Unlisted, NotRemote, LOCAL, Never),
    cap("ax_spec_approve", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_spec_flag", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_spec_review", Unlisted, NotRemote, LOCAL, Never),
    cap("ax_spec_policy", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_spec_compatibility", Unlisted, NotRemote, LOCAL, Never),
    cap("ax_neural_search", Core, NotRemote, LOCAL, Never),
    cap("ax_neural_rank", Core, NotRemote, LOCAL, Never),
    cap("ax_neural_predict", Core, NotRemote, LOCAL, Never),
    cap("ax_neural_explain", Core, NotRemote, LOCAL, Never),
    cap("ax_neural_model_list", Core, NotRemote, LOCAL, Never),
    cap("ax_neural_model_status", Core, NotRemote, LOCAL, Never),
    cap("ax_neural_benchmark", Core, NotRemote, LOCAL, Never),
    cap("ax_neural_benchmark_abc", Unlisted, NotRemote, LOCAL, Never),
    cap("ax_neural_embed_bakeoff", Unlisted, NotRemote, LOCAL, Never),
    cap("ax_neural_agent_eval", Unlisted, NotRemote, LOCAL, Never),
    cap("ax_neural_graph", Unlisted, NotRemote, LOCAL, Never),
    cap("ax_neural_evaluate", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_neural_feedback", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_neural_learn", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_neural_register", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_neural_promote", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_neural_rollback", Unlisted, NotRemote, LOCAL, Always),
    cap("ax_neural_share", Unlisted, NotRemote, LOCAL, Always),
];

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
    /// quota is a refusal by configuration (`prohibited`). `None` for a
    /// string it does not know.
    pub fn from_knowledge_code(code: &str) -> Option<ErrorCode> {
        Some(match code {
            "prohibited" | "quota" => Self::Prohibited,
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
            assert_eq!(remote_only, !c.cli.tool, "{}", c.id);
            assert_eq!(
                c.remote == RemoteTier::NotRemote,
                c.client_scope == ClientScope::NotRemote,
                "{}",
                c.id
            );
            if remote_only {
                assert_eq!(c.discovery, Discovery::Unlisted, "{}", c.id);
            }
        }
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
        assert_eq!(c.rest, None);
        assert_eq!(c.rest_exception, Some(LEARNED_MEMORY_REST_EXCEPTION));
    }

    #[test]
    fn parity_tools_have_a_rest_mapping_or_a_stated_exception() {
        for id in REST_PARITY_REQUIRED {
            let c = get(id).unwrap_or_else(|| panic!("{id} is not registered"));
            assert!(
                c.rest.is_some() != c.rest_exception.is_some(),
                "{id}: needs exactly one of a REST mapping and a REST exception"
            );
        }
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
}

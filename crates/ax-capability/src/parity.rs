//! The parity set of AX-SPEC-INTELLIGENCE-001 section 3 as data (P12.A,
//! plan decision 2).
//!
//! Section 3 requires, for 15 operations, an actual tested mapping on MCP,
//! the CLI and REST, or an explicit, justified, discoverable exception.
//! [`PARITY_OPERATIONS`] holds one entry per operation with a
//! [`ParityBinding`] per transport. It replaces the old
//! `REST_PARITY_REQUIRED` list.
//!
//! What a mapping means per transport:
//! - MCP: the tool (local `tools/list` or the remote MCP route) with the
//!   action when one is named.
//! - CLI: `ax tool <id>`, or the native subcommand ([`crate::CliMapping`],
//!   [`crate::ActionSpec::cli`]).
//! - REST: [`crate::rest_route`] of the capability: its dedicated route, else
//!   the generic route [`crate::GENERIC_TOOL_ROUTE`] (ADR-003, plan
//!   decision 4). Per owner decision OD-30 answer 1 that includes
//!   `ax_learned_memory`.
//!
//! Pure data: no I/O, no dependency.

/// A transport of the parity matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParityTransport {
    Mcp,
    Cli,
    Rest,
}

impl ParityTransport {
    pub const ALL: [ParityTransport; 3] = [Self::Mcp, Self::Cli, Self::Rest];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mcp => "mcp",
            Self::Cli => "cli",
            Self::Rest => "rest",
        }
    }
}

/// One registry capability, optionally narrowed to one of its actions
/// ([`crate::Capability::actions`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParityMapping {
    pub capability: &'static str,
    pub action: Option<&'static str>,
}

/// How one transport offers one operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParityBinding {
    /// The registry capabilities (and actions) that implement it.
    Mapped(&'static [ParityMapping]),
    /// CLI only: native commands (words after `ax`) that implement it
    /// without a registry capability of their own. Checked against the clap
    /// tree by `ax-cli`.
    Command(&'static [&'static str]),
    /// Not offered on this transport, and why.
    Exception { reason: &'static str },
}

impl ParityBinding {
    /// The mappings, empty for a command or an exception.
    pub const fn mappings(&self) -> &'static [ParityMapping] {
        match *self {
            Self::Mapped(mappings) => mappings,
            Self::Command(_) | Self::Exception { .. } => &[],
        }
    }

    /// The reason of an exception.
    pub const fn exception(&self) -> Option<&'static str> {
        match *self {
            Self::Exception { reason } => Some(reason),
            Self::Mapped(_) | Self::Command(_) => None,
        }
    }
}

/// One operation of the section 3 parity list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParityOperation {
    /// A stable id, snake case.
    pub id: &'static str,
    /// The words of section 3.
    pub title: &'static str,
    pub mcp: ParityBinding,
    pub cli: ParityBinding,
    pub rest: ParityBinding,
}

impl ParityOperation {
    pub const fn binding(&self, transport: ParityTransport) -> ParityBinding {
        match transport {
            ParityTransport::Mcp => self.mcp,
            ParityTransport::Cli => self.cli,
            ParityTransport::Rest => self.rest,
        }
    }
}

const fn tool(capability: &'static str) -> ParityMapping {
    ParityMapping {
        capability,
        action: None,
    }
}

const fn action(capability: &'static str, action: &'static str) -> ParityMapping {
    ParityMapping {
        capability,
        action: Some(action),
    }
}

/// The same mappings on all three transports.
const fn everywhere(
    id: &'static str,
    title: &'static str,
    mappings: &'static [ParityMapping],
) -> ParityOperation {
    ParityOperation {
        id,
        title,
        mcp: ParityBinding::Mapped(mappings),
        cli: ParityBinding::Mapped(mappings),
        rest: ParityBinding::Mapped(mappings),
    }
}

/// Why explicit turn begin and finish exist on the CLI only (P12 decision
/// 2).
pub const TURN_EXCEPTION: &str = "explicit turn begin and finish are CLI commands (`ax turn begin`, `ax turn finish`) for agents without MCP: over MCP and REST a turn opens at `ax_preflight` and is read through `ax_sessions` `get`";

// The mapping lists. Named constants, so that each list is a constant
// expression of its own (a borrow in a function argument of a static would
// rely on promotion).
const PREFLIGHT: &[ParityMapping] = &[tool("ax_preflight")];
const WORKING_CONTEXT: &[ParityMapping] = &[tool("ax_session")];
const SESSIONS: &[ParityMapping] = &[tool("ax_sessions")];
const MEMORY: &[ParityMapping] = &[tool("ax_remember"), tool("ax_recall")];
const RULES: &[ParityMapping] = &[tool("ax_rules")];
const SKILLS: &[ParityMapping] = &[tool("ax_skill")];
const SPECIFICATIONS: &[ParityMapping] = &[tool("ax_specs")];
const PLANS: &[ParityMapping] = &[action("ax_specs", "plan")];
const GRAPH: &[ParityMapping] = &[
    tool("ax_explore"),
    tool("ax_node"),
    tool("ax_search"),
    tool("ax_callers"),
    tool("ax_callees"),
    tool("ax_impact"),
];
const ARCHITECTURE: &[ParityMapping] = &[tool("ax_insights"), tool("ax_report")];
const LEARNED_MEMORY: &[ParityMapping] = &[tool("ax_learned_memory")];
const DISCOVERY: &[ParityMapping] = &[tool("ax_capabilities")];
const HEALTH: &[ParityMapping] = &[tool("ax_status")];
const SYNC: &[ParityMapping] = &[tool("ax_sync")];
const TURN_COMMANDS: &[&str] = &["turn begin", "turn finish"];

/// The 15 operations of section 3, in its order.
pub static PARITY_OPERATIONS: &[ParityOperation] = &[
    everywhere("preflight", "preflight", PREFLIGHT),
    everywhere("working_context", "working context", WORKING_CONTEXT),
    everywhere("sessions", "sessions", SESSIONS),
    ParityOperation {
        id: "turns",
        title: "turns",
        mcp: ParityBinding::Exception {
            reason: TURN_EXCEPTION,
        },
        cli: ParityBinding::Command(TURN_COMMANDS),
        rest: ParityBinding::Exception {
            reason: TURN_EXCEPTION,
        },
    },
    everywhere("memory", "store/recall memory", MEMORY),
    everywhere("rules", "rules", RULES),
    everywhere("skills", "skills", SKILLS),
    everywhere("specifications", "specifications", SPECIFICATIONS),
    everywhere("plans", "plans", PLANS),
    everywhere("graph", "graph", GRAPH),
    everywhere("architecture", "architecture", ARCHITECTURE),
    everywhere(
        "learned_memory",
        "Learned Memory queries and authorised management",
        LEARNED_MEMORY,
    ),
    everywhere("discovery", "discovery", DISCOVERY),
    everywhere("health", "health", HEALTH),
    everywhere("sync", "sync", SYNC),
];

/// The parity operation of this id.
pub fn parity_operation(id: &str) -> Option<&'static ParityOperation> {
    PARITY_OPERATIONS.iter().find(|op| op.id == id)
}

/// Whether a capability implements a parity operation on any transport.
pub fn in_parity_set(capability: &str) -> bool {
    PARITY_OPERATIONS.iter().any(|op| {
        ParityTransport::ALL.iter().any(|t| {
            op.binding(*t)
                .mappings()
                .iter()
                .any(|m| m.capability == capability)
        })
    })
}

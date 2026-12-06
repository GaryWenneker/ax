//! The one source of the operating instructions ax seeds into agents
//! (AX-SPEC-INTELLIGENCE-001, P03.A and P03.B).
//!
//! - [`workflow`] holds what an agent should do, independent of how it
//!   reaches ax: the workflows as data, each step naming an operation by its
//!   capability id (`ax_capability::CAPABILITIES`), plus the shared prose
//!   fragments the seeded surfaces embed.
//! - [`reference`] says how one operation is invoked over one [`Transport`]
//!   (MCP, CLI, REST), generated from the capability registry.
//!
//! - [`sections`] adds the fallback order, continuity, evidence and the ax
//!   repository's internal governance, each with an [`Audience`]
//!   ([`audience`], ADR-010).
//! - [`bootstrap`] is the compact entry point; [`managed`] versions the
//!   managed blocks and refreshes only unmodified ones.
//!
//! The three hand-written surfaces take their shared procedures from here:
//! the MCP-mode IDE blocks (`crate::ide_seed`), the CLI-only templates
//! (`ax_installer::cli_only`) and the MCP `server_instructions`
//! (`ax_mcp::tools`).

pub mod audience;
pub mod bootstrap;
pub mod managed;
pub mod reference;
pub mod sections;
pub mod workflow;

pub use audience::{Audience, Audiences};
pub use bootstrap::compact_bootstrap;
pub use sections::{fallback_order, managed_sections};

pub use workflow::{
    directive_capture, expand, memory_procedure, offline_procedure, render, render_all,
    turn_order, Step, Workflow, WORKFLOWS,
};

/// How an agent reaches ax.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    /// The ax MCP server (`tools/call`).
    Mcp,
    /// The `ax` executable.
    Cli,
    /// The REST surface of a configured remote host (ADR-003).
    Rest,
}

impl Transport {
    /// Every transport, in fallback order.
    pub const ALL: [Transport; 3] = [Transport::Mcp, Transport::Cli, Transport::Rest];

    /// The name used in instruction text.
    pub const fn label(self) -> &'static str {
        match self {
            Transport::Mcp => "MCP",
            Transport::Cli => "CLI",
            Transport::Rest => "REST",
        }
    }
}

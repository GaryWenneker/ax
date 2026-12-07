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
//! The three seeded surfaces take their shared procedures and their tool
//! lists from here: the MCP-mode IDE blocks (`crate::ide_seed`), the
//! CLI-only templates (`ax_installer::cli_only`) and the MCP
//! `server_instructions` (`ax_mcp::tools`). The tool lists are generated
//! ([`reference::tool_reference`], [`reference::cli_lifecycle`]).
//!
//! Delivery (P03-R05-F03): the MCP server appends the compact bootstrap to
//! its `instructions`; `ax instructions [--transport mcp|cli|rest|all]
//! [--json]` prints [`reference_document`] for the build it runs in. REST
//! has no route of its own for this text: an agent on REST reads it through
//! the CLI or the MCP server.

pub mod audience;
pub mod bootstrap;
pub mod legacy;
pub mod managed;
pub mod reference;
pub mod remote_note;
pub mod sections;
pub mod workflow;

pub use audience::{Audience, Audiences};
pub use bootstrap::{compact_bootstrap, compact_bootstrap_for};
pub use reference::{cli_lifecycle, reference_document, tool_reference};
pub use sections::{fallback_order, fallback_order_for, managed_sections};

pub use workflow::{
    directive_capture, expand, memory_procedure, offline_procedure, render, render_all, turn_order,
    Step, Workflow, WORKFLOWS,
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

    /// The lower-case name a command line takes (`ax instructions
    /// --transport mcp`).
    pub const fn name(self) -> &'static str {
        match self {
            Transport::Mcp => "mcp",
            Transport::Cli => "cli",
            Transport::Rest => "rest",
        }
    }

    /// The transports a command-line name stands for: one transport, or
    /// every transport for `all`. `None` for any other name.
    pub fn named(name: &str) -> Option<Vec<Transport>> {
        if name.eq_ignore_ascii_case("all") {
            return Some(Transport::ALL.to_vec());
        }
        Transport::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(name))
            .map(|t| vec![t])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_names_round_trip() {
        for t in Transport::ALL {
            assert_eq!(Transport::named(t.name()), Some(vec![t]));
        }
        assert_eq!(Transport::named("all"), Some(Transport::ALL.to_vec()));
        assert_eq!(Transport::named("grpc"), None);
    }
}

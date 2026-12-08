//! MCP server for ax.

pub mod access_tool;
/// `ax_admin`: the admin action log and the governance view (P13.G).
pub mod admin_tool;
/// The orchestration service in a long-running ax process.
/// `ax agent migrate`: stored agents into policy (agent-orchestration-overhaul SPEC-04).
#[cfg(feature = "orchestration")]
pub mod agent_editor;
#[cfg(feature = "orchestration")]
pub mod agent_migration;
/// Discovery: `ax_capabilities`, `ax capabilities` and the parity matrix (P12).
pub mod capabilities;
#[cfg(test)]
mod capability_coherence;
pub mod chat_session;
pub mod context_budget;
pub mod daemon;
pub mod daemon_conn;
pub mod daemon_lock;
pub mod daemon_paths;
pub mod engine;
pub mod event_source;
pub mod exe_identity;
pub mod graph_view;
#[cfg(feature = "intelligence")]
pub mod intelligence_hook;
pub mod invoke;
pub mod links;
pub mod liveness_watchdog;
pub mod neural_tool;
pub mod offline_tool;
#[cfg(feature = "orchestration")]
pub mod orchestration_host;
pub mod perf;
pub mod pi_knowledge;
pub mod policy_session;
pub mod ppid_watchdog;
pub mod protocol;
pub mod proxy;
pub mod proxy_pump;
pub mod remote;
pub mod request_context;
pub mod server;
pub mod settings_tool;
pub mod smart_output;
pub mod staleness;
#[cfg(test)]
pub(crate) mod test_env;
pub mod tool_filter;
mod tool_schemas;
pub mod tools;
pub mod transport;
pub mod verbose;

pub use daemon::run_daemon;
pub use engine::McpEngine;
pub use invoke::{call_tool, format_tool_result};
pub use liveness_watchdog::run_watchdog_child;
pub use proxy::{attach_or_spawn, restart_daemon, DaemonRestartReport};
pub use server::{resolve_mcp_project_root, run_stdio_server};
pub use tools::ToolHandler;
pub use transport::{JsonRpcRequest, JsonRpcResponse, StdioTransport};

/// Whether this build has the `orchestration` feature (SPEC-12 V8).
pub const ORCHESTRATION_BUILT_IN: bool = cfg!(feature = "orchestration");

/// What a build without the `orchestration` feature says of the module.
pub const ORCHESTRATION_NOT_BUILT_IN: &str = "agent orchestration is not built in to this ax";

/// The orchestration limits that `ax budget` and `ax_budget` show beside the
/// monthly budget (SPEC-11 U3). In a build without the `orchestration`
/// feature the module is not built in and nothing of it is read (SPEC-12 V8).
pub async fn orchestration_budget(root: &std::path::Path) -> serde_json::Value {
    #[cfg(feature = "orchestration")]
    {
        Box::pin(orchestration_host::budget_section(root)).await
    }
    #[cfg(not(feature = "orchestration"))]
    {
        let _ = root;
        serde_json::json!({
            "module": "not built in",
            "reason": ORCHESTRATION_NOT_BUILT_IN,
            "limits": [],
            "errors": [],
            "usage": null,
            "text": format!("Orchestration limits: {ORCHESTRATION_NOT_BUILT_IN}"),
        })
    }
}

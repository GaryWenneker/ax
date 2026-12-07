//! MCP server for ax.

pub mod access_tool;
/// The orchestration service in a long-running ax process.
/// `ax agent migrate`: stored agents into policy (agent-orchestration-overhaul SPEC-04).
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

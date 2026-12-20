//! ax-admin: a local admin application for a remote Ax.
//!
//! The browser talks to this process on loopback. This process is the only
//! thing that talks to the remote Ax, and it does so through the remote MCP
//! endpoint (`https://host/projects/<id>/mcp`) and nothing else.
pub mod cli;
pub mod diagnostics;
pub mod discover;
pub mod environments;
pub mod folders;
pub mod init;
pub mod keep_awake;
pub mod login;
pub mod mcp;
pub mod processes;
pub mod public;
pub mod secrets;
pub mod server;
pub mod shared_servers;
pub mod shared_suggestions;
pub mod store;
pub mod update;

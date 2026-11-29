//! Authenticated remote MCP and native browser sign-in. Stdio remains unchanged.
pub mod auth;
pub mod config;
pub mod export;
pub mod keys;
pub mod oauth;
pub mod probe;
pub mod publications;
pub mod server;

pub use ax_remote_client::{client, credentials};
pub use config::RemoteConfig;
pub use server::{serve, serve_on};

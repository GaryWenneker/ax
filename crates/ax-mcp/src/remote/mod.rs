//! Authenticated remote MCP and native browser sign-in. Stdio remains unchanged.
pub mod api_keys;
pub mod auth;
pub mod config;
pub mod export;
pub mod global_policy;
#[cfg(feature = "intelligence")]
pub mod intelligence_rest;
pub mod keys;
pub mod knowledge_export;
pub mod live;
pub mod login;
pub mod oauth;
#[cfg(feature = "orchestration")]
pub mod orchestration;
pub mod plugins;
pub mod policy_pack;
pub mod policy_review;
pub mod policy_share;
pub mod probe;
pub mod publications;
#[cfg(feature = "replication")]
pub mod replication;
pub mod runtime_file;
pub mod server;
pub mod setup;
pub mod sign_ins;
pub mod tools_rest;
pub mod vault_folders;

pub use ax_remote_client::{client, credentials};
pub use config::RemoteConfig;
pub use server::{serve, serve_from_file, serve_on};

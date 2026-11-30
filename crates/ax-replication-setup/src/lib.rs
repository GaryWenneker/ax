//! Replication setup for one project on this machine: the saved settings, the
//! credentials in the OS credential store, and the managed `ax server run`
//! service. The Command Center and the remote MCP server both call this, so a
//! service set up by one is found and controlled by the other.
pub mod credentials;
pub mod server_config;
pub mod server_discovery;
pub mod server_network;
pub mod server_node_credential;
pub mod setup;
pub mod tool;

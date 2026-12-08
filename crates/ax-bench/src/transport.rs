//! Transport parity (P15.E): one read set over local MCP, remote MCP,
//! REST and the CLI, in process. Owned by round R06, which builds the
//! remote router with `tower::ServiceExt` as `ax-mcp`'s `rest_tools.rs`
//! does and normalises answers before comparing them. REST forbidden is
//! measured as 403 `prohibited` (OD-31). R01 fixes the transport names.

use serde::{Deserialize, Serialize};

/// A transport the parity read set runs over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    LocalMcp,
    RemoteMcp,
    Rest,
    Cli,
}

impl Transport {
    pub const ALL: [Transport; 4] = [
        Transport::LocalMcp,
        Transport::RemoteMcp,
        Transport::Rest,
        Transport::Cli,
    ];
}

/// One read whose normalised answers differ between transports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportMismatch {
    pub read: String,
    pub transports: Vec<Transport>,
    pub detail: String,
}

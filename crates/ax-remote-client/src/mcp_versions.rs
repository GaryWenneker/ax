//! The MCP specification revisions ax speaks: the single list every ax server
//! and client reads (`ax_mcp::protocol` re-exports it). It lives here so that
//! small tools such as ax-admin share it without linking the indexing engine.
//! Spec: `specs/2026-12-04-mcp-dual-era/SPEC.md`.

/// How a client of a version talks to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Era {
    /// Version, client info and capabilities travel with every request.
    Modern,
    /// `initialize` handshake; a session on Streamable HTTP.
    Legacy,
}

/// One MCP specification revision ax supports.
#[derive(Debug, Clone, Copy)]
pub struct SpecVersion {
    pub id: &'static str,
    pub era: Era,
    /// The day after which this version must leave [`SUPPORTED`] (`YYYY-MM-DD`).
    pub sunset: Option<&'static str>,
}

/// The end of the 12-month deprecation window that 2026-07-28 opened.
const LEGACY_SUNSET: &str = "2027-07-28";

/// Every version ax answers, newest first.
pub const SUPPORTED: &[SpecVersion] = &[
    SpecVersion {
        id: "2026-07-28",
        era: Era::Modern,
        sunset: None,
    },
    SpecVersion {
        id: "2025-11-25",
        era: Era::Legacy,
        sunset: None,
    },
    SpecVersion {
        id: "2025-06-18",
        era: Era::Legacy,
        sunset: Some(LEGACY_SUNSET),
    },
    SpecVersion {
        id: "2025-03-26",
        era: Era::Legacy,
        sunset: Some(LEGACY_SUNSET),
    },
];

/// The legacy entries of [`SUPPORTED`], newest first. A constant, so clients
/// such as ax-admin can index it; a test keeps it equal to [`SUPPORTED`].
pub const LEGACY_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

/// The newest version `initialize` negotiates.
pub const LATEST_LEGACY: &str = LEGACY_VERSIONS[0];

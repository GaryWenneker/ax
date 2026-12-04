//! The MCP protocol versions ax speaks, and the request metadata of the
//! stateless (2026-07-28 and later) era.
//!
//! The version list itself is `ax_remote_client::mcp_versions`, re-exported
//! here: the local stdio server, the daemon, the remote server, ax-admin and
//! the ax login check all read that one list. Spec:
//! `specs/2026-12-04-mcp-dual-era/SPEC.md`.

use serde_json::{json, Value};

// The version table lives in `ax-remote-client`, which ax-admin links
// without the indexing engine. This module is its only server-side door.
pub use ax_remote_client::mcp_versions::{
    Era, SpecVersion, LATEST_LEGACY, LEGACY_VERSIONS, SUPPORTED,
};

/// `_meta` keys a modern request carries.
pub const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const META_CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
pub const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
pub const META_LOG_LEVEL: &str = "io.modelcontextprotocol/logLevel";
pub const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// JSON-RPC error codes of the 2026-07-28 specification.
pub const UNSUPPORTED_PROTOCOL_VERSION: i32 = -32022;
pub const HEADER_MISMATCH: i32 = -32020;
pub const MISSING_REQUIRED_CLIENT_CAPABILITY: i32 = -32021;

/// How long a client may reuse a `tools/list` or `server/discover` answer.
/// The tool list changes when project policy appears, so it stays short.
pub const LIST_TTL_MS: u64 = 60_000;
/// Answers depend on the project and, remotely, on the caller's grants.
pub const CACHE_SCOPE: &str = "private";

/// Every supported version id, newest first.
pub fn supported_ids() -> Vec<&'static str> {
    SUPPORTED.iter().map(|v| v.id).collect()
}

fn era_of(id: &str) -> Option<Era> {
    SUPPORTED.iter().find(|v| v.id == id).map(|v| v.era)
}

/// Whether `id` is a supported stateless-era version.
pub fn is_modern(id: &str) -> bool {
    era_of(id) == Some(Era::Modern)
}

/// The version a modern request names in `params._meta`; `None` for a legacy request.
pub fn request_version(params: &Value) -> Option<&str> {
    params
        .get("_meta")
        .and_then(|m| m.get(META_PROTOCOL_VERSION))
        .and_then(Value::as_str)
}

/// The client name a modern request names in `params._meta`.
pub fn client_name(params: &Value) -> Option<&str> {
    params
        .get("_meta")
        .and_then(|m| m.get(META_CLIENT_INFO))
        .and_then(|info| info.get("name"))
        .and_then(Value::as_str)
}

/// Whether a modern request asked for log notifications. Without it the
/// server must not send `notifications/message` for that request.
pub fn wants_logs(params: &Value) -> bool {
    params
        .get("_meta")
        .and_then(|m| m.get(META_LOG_LEVEL))
        .is_some_and(|level| !level.is_null())
}

/// The version `initialize` answers with: the requested one when it is a
/// supported legacy version, otherwise [`LATEST_LEGACY`]. A stateless-era
/// version is never negotiated through the handshake.
pub fn negotiate_legacy(requested: Option<&str>) -> &'static str {
    LEGACY_VERSIONS
        .iter()
        .find(|v| Some(**v) == requested)
        .copied()
        .unwrap_or(LATEST_LEGACY)
}

/// The `data` of an `UnsupportedProtocolVersionError`.
pub fn unsupported_version_data(requested: Option<&str>) -> Value {
    json!({ "supported": supported_ids(), "requested": requested })
}

pub const UNSUPPORTED_VERSION_MESSAGE: &str = "Unsupported protocol version";

/// Marks a modern result as final (not `input_required`).
pub fn mark_complete(result: &mut Value) {
    if let Some(obj) = result.as_object_mut() {
        obj.entry("resultType").or_insert_with(|| json!("complete"));
    }
}

/// Adds the cache hints a modern list or discover result must carry.
pub fn mark_cacheable(result: &mut Value) {
    if let Some(obj) = result.as_object_mut() {
        obj.insert("ttlMs".into(), json!(LIST_TTL_MS));
        obj.insert("cacheScope".into(), json!(CACHE_SCOPE));
    }
}

/// The `server/discover` result for a server with these instructions.
pub fn discover_result(instructions: &str) -> Value {
    let mut result = json!({
        "supportedVersions": supported_ids(),
        "capabilities": { "tools": {} },
        "instructions": instructions,
        "_meta": {
            META_SERVER_INFO: { "name": "ax", "version": env!("CARGO_PKG_VERSION") }
        },
    });
    mark_complete(&mut result);
    mark_cacheable(&mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_list_matches_supported() {
        let legacy: Vec<_> = SUPPORTED
            .iter()
            .filter(|v| v.era == Era::Legacy)
            .map(|v| v.id)
            .collect();
        assert_eq!(legacy, LEGACY_VERSIONS);
    }

    #[test]
    fn newest_first() {
        let ids = supported_ids();
        let mut sorted = ids.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(ids, sorted);
        assert_eq!(SUPPORTED[0].era, Era::Modern);
    }

    #[test]
    fn old_http_sse_era_is_dropped() {
        assert!(!supported_ids().contains(&"2024-11-05"));
    }

    /// Behavior 16: a version past its sunset fails the build until it is removed.
    #[test]
    fn no_version_outlives_its_sunset() {
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
        for v in SUPPORTED {
            if let Some(sunset) = v.sunset {
                assert!(
                    today.as_str() <= sunset,
                    "MCP {} passed its sunset {sunset}: remove it from ax_remote_client::mcp_versions::SUPPORTED and LEGACY_VERSIONS",
                    v.id
                );
            }
        }
    }

    #[test]
    fn era_detection() {
        let modern = json!({"_meta": {META_PROTOCOL_VERSION: "2026-07-28"}});
        assert_eq!(request_version(&modern), Some("2026-07-28"));
        assert!(is_modern("2026-07-28"));
        assert!(!is_modern("2025-11-25"));
        assert!(!is_modern("1900-01-01"));
        assert_eq!(
            request_version(&json!({"protocolVersion": "2025-11-25"})),
            None
        );
        assert_eq!(request_version(&Value::Null), None);
    }

    #[test]
    fn legacy_negotiation_never_offers_modern() {
        assert_eq!(negotiate_legacy(Some("2025-06-18")), "2025-06-18");
        assert_eq!(negotiate_legacy(Some("2026-07-28")), LATEST_LEGACY);
        assert_eq!(negotiate_legacy(Some("2024-11-05")), LATEST_LEGACY);
        assert_eq!(negotiate_legacy(None), LATEST_LEGACY);
    }

    #[test]
    fn logs_only_on_request() {
        assert!(!wants_logs(&json!({"_meta": {}})));
        assert!(wants_logs(&json!({"_meta": {META_LOG_LEVEL: "info"}})));
    }

    #[test]
    fn discover_shape() {
        let d = discover_result("hi");
        assert_eq!(d["resultType"], "complete");
        assert_eq!(d["supportedVersions"][0], "2026-07-28");
        assert_eq!(d["capabilities"], json!({"tools": {}}));
        assert!(d["capabilities"].get("extensions").is_none());
        assert_eq!(d["_meta"][META_SERVER_INFO]["name"], "ax");
        assert_eq!(d["ttlMs"], LIST_TTL_MS);
        assert_eq!(d["cacheScope"], CACHE_SCOPE);
    }
}

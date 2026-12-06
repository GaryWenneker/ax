//! REST access to AX Intelligence, for scripts and the admin without an MCP
//! session. Every route answers the same JSON as the `ax_intelligence` tool
//! and goes through the same bearer authentication, admin grant, request
//! limits and per-project write lock as the MCP endpoint.
//!
//!   GET  /v1/projects/{project}/intelligence/{action}   read actions only
//!   POST /v1/projects/{project}/intelligence/{action}   body: the arguments
//!   GET  /v1/openapi/intelligence.json                  this API, OpenAPI 3.1

use ax_remote_client::capability::ErrorCode;
use axum::http::StatusCode;
use serde_json::{json, Value};

/// Every action the routes accept, read actions first.
pub fn actions() -> (Vec<&'static str>, Vec<&'static str>) {
    let reads = ax_intelligence::dispatch::READ_ACTIONS
        .iter()
        .chain(ax_intelligence::actions::READ_ACTIONS)
        .copied()
        .collect();
    let writes = ax_intelligence::dispatch::WRITE_ACTIONS
        .iter()
        .chain(ax_intelligence::actions::WRITE_ACTIONS)
        .copied()
        .collect();
    (reads, writes)
}

pub fn is_write(action: &str) -> bool {
    actions().1.contains(&action)
}

pub fn is_known(action: &str) -> bool {
    let (reads, writes) = actions();
    reads.contains(&action) || writes.contains(&action)
}

/// The statuses this route served for the `ax_intelligence` error codes
/// before the ADR-002 taxonomy was wired in, kept as a reviewed compatibility
/// table (P02-C01 decision on P02-R05-F05). The REST instructions document
/// them (`INTELLIGENCE_STATUS` in `ax-policy`). Changing one is a breaking
/// change for REST clients and goes into the release notes. Where an entry
/// differs from [`ErrorCode::http_status`] the table wins; the test lists
/// those differences.
pub const COMPATIBILITY_STATUS: &[(&str, u16)] = &[
    ("config_invalid", 400),
    ("config_escalation", 400),
    ("unsupported_schema_version", 400),
    ("permission_denied", 403),
    ("budget_exceeded", 409),
    ("price_unknown", 409),
    ("currency_rate_missing", 409),
    ("budget_coordination_unavailable", 409),
    ("too_large", 413),
    ("offline_mode", 422),
    ("disabled", 422),
    ("provider_not_allowed", 422),
    ("blocked_secret", 422),
    ("rate_limited", 429),
    ("storage", 500),
    ("credential_store_unavailable", 500),
    // The provider failures behind this route, served as "any other code".
    ("cancelled", 502),
    ("auth_failed", 502),
    ("credential_missing", 502),
    ("credential_unsafe", 502),
    ("model_not_found", 502),
    ("provider_unavailable", 502),
    ("provider_overloaded", 502),
    ("request_rejected", 502),
    ("malformed_response", 502),
    ("no_provider", 502),
    ("not_implemented", 502),
    ("timeout", 504),
];

/// The HTTP status of an error code of this route: the compatibility table
/// for the codes it served before, else [`ErrorCode::http_status`] of the
/// code's taxonomy entry (an `ax_intelligence` code or a taxonomy code), else
/// 502 for a code neither knows.
///
/// The body names no code literally: the codes are in the table above
/// (`instructions_transports` reads this function up to its `_ =>` arm).
pub fn status_of(code: &str) -> StatusCode {
    let compatible = COMPATIBILITY_STATUS
        .iter()
        .find(|(known, _)| *known == code)
        .map(|(_, status)| *status);
    let status = match compatible {
        Some(status) => Some(status),
        _ => ErrorCode::from_intelligence_code(code)
            .or_else(|| ErrorCode::parse(code))
            .map(ErrorCode::http_status),
    };
    status
        .and_then(|status| StatusCode::from_u16(status).ok())
        .unwrap_or(StatusCode::BAD_GATEWAY)
}

/// One error body for every failure of these routes.
pub fn error_body(code: &str, message: &str) -> Value {
    json!({ "error": { "code": code, "message": message } })
}

/// The OpenAPI document. Generated from the action lists, so a new action
/// is in it by construction; the test checks the routes against it.
pub fn openapi() -> Value {
    let (reads, writes) = actions();
    let error = json!({
        "description": "The action failed",
        "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Error" } } }
    });
    let ok = json!({
        "description": "The same JSON as the ax_intelligence MCP tool",
        "content": { "application/json": { "schema": { "type": "object" } } }
    });
    let responses = json!({
        "200": ok,
        "400": error, "401": { "description": "No or invalid bearer token" },
        "403": error, "404": error, "405": error, "409": error, "413": error,
        "422": error, "429": error, "500": error, "504": error
    });
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "AX Intelligence",
            "version": "1",
            "description": "Optional analysis of the context ax delivers. Every route needs an admin grant on the project. A credential value is never accepted."
        },
        "servers": [{ "url": "/" }],
        "security": [{ "bearer": [] }],
        "components": {
            "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer", "description": "An ax API key, an access token of the configured identity provider, or a client token, with ax:admin on the project" } },
            "schemas": {
                "Error": {
                    "type": "object",
                    "required": ["error"],
                    "properties": { "error": { "type": "object", "required": ["code", "message"], "properties": { "code": { "type": "string" }, "message": { "type": "string" } } } }
                }
            },
            "parameters": {
                "project": { "name": "project", "in": "path", "required": true, "schema": { "type": "string" } }
            }
        },
        "paths": {
            "/v1/projects/{project}/intelligence/{action}": {
                "get": {
                    "summary": "Run a read action",
                    "parameters": [
                        { "$ref": "#/components/parameters/project" },
                        { "name": "action", "in": "path", "required": true, "schema": { "type": "string", "enum": reads } },
                        { "name": "limit", "in": "query", "required": false, "schema": { "type": "integer" }, "description": "Page size of usage, audit and job lists" },
                        { "name": "cursor", "in": "query", "required": false, "schema": { "type": "integer" }, "description": "Where the next page starts, from nextCursor" }
                    ],
                    "responses": responses
                },
                "post": {
                    "summary": "Run any action; the body holds its arguments",
                    "parameters": [
                        { "$ref": "#/components/parameters/project" },
                        { "name": "action", "in": "path", "required": true, "schema": { "type": "string", "enum": reads.iter().chain(writes.iter()).collect::<Vec<_>>() } }
                    ],
                    "requestBody": { "required": false, "content": { "application/json": { "schema": { "type": "object" } } } },
                    "responses": responses
                }
            },
            "/v1/openapi/intelligence.json": {
                "get": { "summary": "This document", "security": [], "responses": { "200": { "description": "OpenAPI 3.1" } } }
            }
        }
    })
}

/// Arguments from a GET query string: `limit` and `cursor` as numbers,
/// anything else as text.
pub fn query_args(query: Option<&str>) -> Value {
    let mut args = serde_json::Map::new();
    for pair in query
        .unwrap_or("")
        .split('&')
        .filter(|pair| !pair.is_empty())
    {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = percent_decode(value);
        let parsed = match key {
            "limit" | "cursor" | "fromMs" | "toMs" => value
                .parse::<i64>()
                .map(Value::from)
                .unwrap_or(Value::String(value)),
            _ => Value::String(value),
        };
        args.insert(percent_decode(key), parsed);
    }
    Value::Object(args)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.replace('+', " ").into_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&String::from_utf8_lossy(&bytes[i + 1..i + 3]), 16)
            {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_intelligence::error::IntelligenceError as E;

    /// Every code `ax_intelligence` can fail with.
    fn every_code() -> Vec<String> {
        [
            E::Disabled,
            E::ConfigInvalid {
                key: "k".into(),
                reason: "r".into(),
            },
            E::ConfigEscalation { key: "k".into() },
            E::UnsupportedSchemaVersion {
                found: 9,
                supported: 1,
            },
            E::Timeout,
            E::Cancelled,
            E::OfflineMode,
            E::PermissionDenied,
            E::ProviderNotAllowed,
            E::AuthFailed,
            E::ModelNotFound,
            E::RateLimited {
                retry_after_ms: None,
            },
            E::ProviderUnavailable,
            E::ProviderOverloaded,
            E::RequestRejected,
            E::MalformedResponse("m".into()),
            E::BudgetExceeded,
            E::PriceUnknown,
            E::CurrencyRateMissing,
            E::CredentialStoreUnavailable,
            E::CredentialMissing,
            E::CredentialUnsafe("u"),
            E::BlockedSecret,
            E::TooLarge,
            E::NoProvider,
            E::BudgetCoordinationUnavailable,
            E::Storage("s".into()),
            E::NotImplemented,
        ]
        .iter()
        .map(|error| error.code().to_string())
        .collect()
    }

    /// `status_of` as it was before the taxonomy was wired in.
    fn served_before(code: &str) -> StatusCode {
        match code {
            "permission_denied" => StatusCode::FORBIDDEN,
            "config_invalid" | "config_escalation" | "unsupported_schema_version" => {
                StatusCode::BAD_REQUEST
            }
            "too_large" => StatusCode::PAYLOAD_TOO_LARGE,
            "timeout" => StatusCode::GATEWAY_TIMEOUT,
            "budget_exceeded"
            | "price_unknown"
            | "currency_rate_missing"
            | "budget_coordination_unavailable" => StatusCode::CONFLICT,
            "offline_mode" | "disabled" | "provider_not_allowed" | "blocked_secret" => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            "rate_limited" => StatusCode::TOO_MANY_REQUESTS,
            "storage" | "credential_store_unavailable" => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_GATEWAY,
        }
    }

    #[test]
    fn every_intelligence_code_keeps_the_status_it_was_served_with() {
        let codes = every_code();
        for code in &codes {
            assert!(
                COMPATIBILITY_STATUS.iter().any(|(known, _)| known == code),
                "{code} is not in the compatibility table"
            );
            assert_eq!(status_of(code), served_before(code), "{code}");
        }
        for (code, _) in COMPATIBILITY_STATUS {
            assert!(
                codes.iter().any(|known| known == code),
                "{code} is not an ax_intelligence code"
            );
        }
        assert_eq!(COMPATIBILITY_STATUS.len(), codes.len());
    }

    #[test]
    fn codes_outside_the_table_take_the_taxonomy_status() {
        for code in ErrorCode::ALL {
            if COMPATIBILITY_STATUS
                .iter()
                .any(|(known, _)| *known == code.as_str())
            {
                continue;
            }
            assert_eq!(
                status_of(code.as_str()).as_u16(),
                code.http_status(),
                "{}",
                code.as_str()
            );
        }
        assert_eq!(status_of("unavailable"), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(status_of("unauthenticated"), StatusCode::UNAUTHORIZED);
        assert_eq!(status_of("no_such_code"), StatusCode::BAD_GATEWAY);
    }

    /// The reviewed differences: only these intelligence codes are served with
    /// the status their taxonomy code names. Moving a code onto the taxonomy
    /// is a breaking REST change (P02-C01).
    #[test]
    fn the_table_agrees_with_the_taxonomy_only_where_reviewed() {
        let agreeing: Vec<&str> = COMPATIBILITY_STATUS
            .iter()
            .filter(|(code, status)| {
                ErrorCode::from_intelligence_code(code).map(ErrorCode::http_status) == Some(*status)
            })
            .map(|(code, _)| *code)
            .collect();
        assert_eq!(
            agreeing,
            ["config_invalid", "permission_denied", "storage", "timeout"]
        );
    }
}

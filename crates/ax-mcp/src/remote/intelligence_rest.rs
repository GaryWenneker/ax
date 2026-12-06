//! REST access to AX Intelligence, for scripts and the admin without an MCP
//! session. Every route answers the same JSON as the `ax_intelligence` tool
//! and goes through the same bearer authentication, admin grant, request
//! limits and per-project write lock as the MCP endpoint.
//!
//!   GET  /v1/projects/{project}/intelligence/{action}   read actions only
//!   POST /v1/projects/{project}/intelligence/{action}   body: the arguments
//!   GET  /v1/openapi/intelligence.json                  this API, OpenAPI 3.1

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

/// The HTTP status of an intelligence error code.
pub fn status_of(code: &str) -> StatusCode {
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

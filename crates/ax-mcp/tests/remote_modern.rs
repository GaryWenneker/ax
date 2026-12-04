//! The remote server speaks both MCP eras: stateless 2026-07-28 requests and
//! the legacy `initialize` session. Spec: specs/2026-12-04-mcp-dual-era/SPEC.md.
mod common;

use ax_mcp::protocol::{self, Era, SUPPORTED};
use ax_mcp::remote::{
    auth::TokenVerifier,
    server::{router, RemoteState},
};
use axum::{
    body::{to_bytes, Body},
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const KEY: &str = "test-ide-key";
const MODERN: &str = "2026-07-28";

async fn fixture_with(rate_limit: Option<u32>) -> (tempfile::TempDir, Router) {
    common::isolate_process();
    let dir = tempfile::tempdir().unwrap();
    let project = common::indexed_project(dir.path(), "alpha").await;
    let mut config = common::remote_config(
        vec![project],
        vec![common::api_key("ide", KEY, "alpha", false, false)],
    );
    config.validate().unwrap();
    let config = Arc::new(config);
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        common::signing().jwks.clone(),
        reqwest::Client::new(),
    );
    let mut state = RemoteState::new(config, verifier);
    if let Some(limit) = rate_limit {
        state = state.with_modern_rate_limit(limit);
    }
    (dir, router(state))
}

async fn fixture() -> (tempfile::TempDir, Router) {
    fixture_with(None).await
}

fn meta(version: &str) -> Value {
    json!({
        protocol::META_PROTOCOL_VERSION: version,
        protocol::META_CLIENT_CAPABILITIES: {},
        protocol::META_CLIENT_INFO: {"name": "modern-test", "version": "1"},
    })
}

fn modern_body(method: &str, version: &str, mut params: Value) -> Value {
    params["_meta"] = meta(version);
    json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})
}

/// Sends `body` with `extra` headers. No session header unless `extra` has one.
async fn send(
    app: &Router,
    http_method: &str,
    extra: &[(&str, &str)],
    body: Option<&Value>,
) -> (StatusCode, HeaderMap, Value) {
    let mut request = Request::builder()
        .method(http_method)
        .uri("/projects/alpha/mcp")
        .header("accept", "application/json, text/event-stream")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {KEY}"));
    for (name, value) in extra {
        request = request.header(*name, *value);
    }
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    (status, headers, value)
}

/// A modern POST with headers that agree with the body.
async fn modern(app: &Router, method: &str, params: Value) -> (StatusCode, HeaderMap, Value) {
    let body = modern_body(method, MODERN, params);
    let name = body["params"]["name"].as_str().unwrap_or("").to_owned();
    let mut headers = vec![("mcp-protocol-version", MODERN), ("mcp-method", method)];
    if method == "tools/call" {
        headers.push(("mcp-name", name.as_str()));
    }
    send(app, "POST", &headers, Some(&body)).await
}

#[tokio::test]
async fn discover_lists_every_version_and_matches_initialize_instructions() {
    let (_dir, app) = fixture().await;
    let (status, headers, body) = modern(&app, "server/discover", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(headers.get("mcp-session-id").is_none());
    let result = &body["result"];
    assert_eq!(result["resultType"], "complete");
    assert_eq!(
        result["supportedVersions"],
        json!(protocol::supported_ids())
    );
    assert_eq!(result["capabilities"], json!({"tools": {}}));
    assert_eq!(result["_meta"][protocol::META_SERVER_INFO]["name"], "ax");
    assert!(result["ttlMs"].is_u64());
    assert_eq!(result["cacheScope"], "private");

    let (_, _, init) = common::post(
        &app,
        "alpha",
        Some(KEY),
        None,
        common::initialize_request("legacy"),
    )
    .await;
    assert_eq!(result["instructions"], init["result"]["instructions"]);
}

#[tokio::test]
async fn stateless_tools_list_and_call_need_no_handshake() {
    let (_dir, app) = fixture().await;
    let (status, headers, body) = modern(&app, "tools/list", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(headers.get("mcp-session-id").is_none());
    assert_eq!(body["result"]["resultType"], "complete");
    assert_eq!(body["result"]["cacheScope"], "private");
    assert!(body["result"]["tools"]
        .as_array()
        .is_some_and(|t| !t.is_empty()));

    let (status, headers, body) = modern(
        &app,
        "tools/call",
        json!({"name": "ax_status", "arguments": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(headers.get("mcp-session-id").is_none());
    assert_eq!(body["result"]["resultType"], "complete");
    assert!(body["result"]["content"].is_array(), "{body}");
}

#[tokio::test]
async fn stateless_calls_keep_principal_permissions() {
    let (_dir, app) = fixture().await;
    // The key has no write grant.
    let (_, _, body) = modern(
        &app,
        "tools/call",
        json!({"name": "ax_remember", "arguments": {"content": "x"}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    assert_eq!(body["result"]["resultType"], "complete", "{body}");
    assert!(
        body["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("ax:write")),
        "{body}"
    );
    // Without a bearer the request is not served.
    let body = modern_body("tools/list", MODERN, json!({}));
    let response = app
        .clone()
        .oneshot(
            Request::post("/projects/alpha/mcp")
                .header("accept", "application/json, text/event-stream")
                .header("content-type", "application/json")
                .header("mcp-protocol-version", MODERN)
                .header("mcp-method", "tools/list")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn unsupported_version_lists_supported_ones() {
    let (_dir, app) = fixture().await;
    let body = modern_body("tools/list", "1900-01-01", json!({}));
    let (status, _, reply) = send(
        &app,
        "POST",
        &[
            ("mcp-protocol-version", "1900-01-01"),
            ("mcp-method", "tools/list"),
        ],
        Some(&body),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        reply["error"]["code"],
        protocol::UNSUPPORTED_PROTOCOL_VERSION
    );
    assert_eq!(
        reply["error"]["data"]["supported"],
        json!(protocol::supported_ids())
    );
    assert_eq!(reply["error"]["data"]["requested"], "1900-01-01");
}

#[tokio::test]
async fn headers_that_disagree_with_the_body_are_refused() {
    let (_dir, app) = fixture().await;
    let body = modern_body("tools/list", MODERN, json!({}));
    for headers in [
        vec![
            ("mcp-protocol-version", "2025-11-25"),
            ("mcp-method", "tools/list"),
        ],
        vec![
            ("mcp-protocol-version", MODERN),
            ("mcp-method", "tools/call"),
        ],
    ] {
        let (status, _, reply) = send(&app, "POST", &headers, Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{headers:?}");
        assert_eq!(reply["error"]["code"], protocol::HEADER_MISMATCH, "{reply}");
    }
    let call = modern_body("tools/call", MODERN, json!({"name": "ax_status"}));
    let (status, _, reply) = send(
        &app,
        "POST",
        &[
            ("mcp-protocol-version", MODERN),
            ("mcp-method", "tools/call"),
            ("mcp-name", "ax_explore"),
        ],
        Some(&call),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(reply["error"]["code"], protocol::HEADER_MISMATCH);
}

#[tokio::test]
async fn missing_transport_headers_are_refused() {
    let (_dir, app) = fixture().await;
    let list = modern_body("tools/list", MODERN, json!({}));
    let (status, _, reply) = send(
        &app,
        "POST",
        &[("mcp-protocol-version", MODERN)],
        Some(&list),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(reply["error"]["code"].is_i64(), "{reply}");
    let call = modern_body("tools/call", MODERN, json!({"name": "ax_status"}));
    let (status, _, reply) = send(
        &app,
        "POST",
        &[
            ("mcp-protocol-version", MODERN),
            ("mcp-method", "tools/call"),
        ],
        Some(&call),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(reply["error"]["code"].is_i64(), "{reply}");
}

#[tokio::test]
async fn stale_session_header_is_ignored_on_stateless_requests() {
    let (_dir, app) = fixture().await;
    let body = modern_body("tools/list", MODERN, json!({}));
    let (status, headers, reply) = send(
        &app,
        "POST",
        &[
            ("mcp-protocol-version", MODERN),
            ("mcp-method", "tools/list"),
            ("mcp-session-id", "no-such-session"),
        ],
        Some(&body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert!(headers.get("mcp-session-id").is_none());
}

#[tokio::test]
async fn get_and_modern_delete_are_not_allowed() {
    let (_dir, app) = fixture().await;
    let (status, _, _) = send(&app, "GET", &[("mcp-protocol-version", MODERN)], None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let (status, _, _) = send(&app, "DELETE", &[("mcp-protocol-version", MODERN)], None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    // Legacy sessions still end with DELETE.
    let (_, headers, _) = common::post(
        &app,
        "alpha",
        Some(KEY),
        None,
        common::initialize_request("legacy"),
    )
    .await;
    let session = headers["mcp-session-id"].to_str().unwrap().to_owned();
    let (status, _, _) = send(
        &app,
        "DELETE",
        &[
            ("mcp-session-id", &session),
            ("mcp-protocol-version", "2025-11-25"),
        ],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn legacy_initialize_never_negotiates_the_stateless_era() {
    let (_dir, app) = fixture().await;
    for requested in [MODERN, "1900-01-01", "2024-11-05"] {
        let (status, _, body) = common::post(
            &app,
            "alpha",
            Some(KEY),
            None,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":requested,"capabilities":{},"clientInfo":{"name":"t","version":"1"}}}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["result"]["protocolVersion"],
            protocol::LATEST_LEGACY,
            "{requested}"
        );
    }
}

#[tokio::test]
async fn request_without_session_or_version_gets_the_modern_error() {
    let (_dir, app) = fixture().await;
    let (status, _, body) = common::post(
        &app,
        "alpha",
        Some(KEY),
        None,
        json!({"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"]["code"],
        protocol::UNSUPPORTED_PROTOCOL_VERSION
    );
    assert_eq!(
        body["error"]["data"]["supported"],
        json!(protocol::supported_ids())
    );
}

#[tokio::test]
async fn stateless_rate_limit_leaves_legacy_sessions_alone() {
    let (_dir, app) = fixture_with(Some(2)).await;
    for _ in 0..2 {
        let (status, _, body) = modern(&app, "tools/list", json!({})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (status, _, _) = modern(&app, "tools/list", json!({})).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // The legacy cap is not touched by modern traffic.
    let (status, headers, _) = common::post(
        &app,
        "alpha",
        Some(KEY),
        None,
        common::initialize_request("legacy"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session = headers["mcp-session-id"].to_str().unwrap().to_owned();
    let (status, _, body) = common::post(
        &app,
        "alpha",
        Some(KEY),
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// Every supported version works in its own era.
#[tokio::test]
async fn protocol_matrix() {
    let (_dir, app) = fixture().await;
    for version in SUPPORTED {
        match version.era {
            Era::Modern => {
                let body = modern_body(
                    "tools/call",
                    version.id,
                    json!({"name": "ax_status", "arguments": {}}),
                );
                let (status, _, reply) = send(
                    &app,
                    "POST",
                    &[
                        ("mcp-protocol-version", version.id),
                        ("mcp-method", "tools/call"),
                        ("mcp-name", "ax_status"),
                    ],
                    Some(&body),
                )
                .await;
                assert_eq!(status, StatusCode::OK, "{}: {reply}", version.id);
                assert_eq!(reply["result"]["resultType"], "complete");
            }
            Era::Legacy => {
                let (status, headers, reply) = common::post(
                    &app,
                    "alpha",
                    Some(KEY),
                    None,
                    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":version.id,"capabilities":{},"clientInfo":{"name":"t","version":"1"}}}),
                )
                .await;
                assert_eq!(status, StatusCode::OK);
                assert_eq!(reply["result"]["protocolVersion"], version.id);
                let session = headers["mcp-session-id"].to_str().unwrap().to_owned();
                let response = app
                    .clone()
                    .oneshot(
                        Request::post("/projects/alpha/mcp")
                            .header("accept", "application/json, text/event-stream")
                            .header("content-type", "application/json")
                            .header("authorization", format!("Bearer {KEY}"))
                            .header("mcp-session-id", &session)
                            .header("mcp-protocol-version", version.id)
                            .body(Body::from(
                                json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"ax_status","arguments":{}}}).to_string(),
                            ))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK, "{}", version.id);
                let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024)
                    .await
                    .unwrap();
                let reply: Value = serde_json::from_slice(&bytes).unwrap();
                assert!(
                    reply["result"]["content"].is_array(),
                    "{}: {reply}",
                    version.id
                );
                assert!(reply["result"].get("resultType").is_none());
            }
        }
    }
}

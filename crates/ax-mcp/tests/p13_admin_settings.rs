//! P13-R09 (AX-SPEC-INTELLIGENCE-001 P13.A and P13.G, plan decisions 1 and
//! 5): learned memory is switched with `ax_settings` by the admin grant over
//! remote MCP; the context and write grants are refused with the same 403
//! over remote MCP and the generic REST route (threat T7); every switch and
//! every refusal leaves one row in the admin log that names the setting
//! keys or the action only, never a value.
//!
//! The machine file (`<isolated home>/.ax/config.json`) is shared by the
//! tests of this binary: only the first test switches anything, and the
//! second checks a key the first never sets.
mod common;

use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{ApiKey, Project, RemoteConfig},
    server::{router, RemoteState},
    tools_rest,
};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const CONTEXT_KEY: &str = "p13-settings-context-key";
const WRITE_KEY: &str = "p13-settings-write-key";
const ADMIN_KEY: &str = "p13-settings-admin-key";

const LAYER: &str = "memoryProviders.enabled";
const LEARNED: &str = "memoryProviders.providers.learned";
const TRAINING: &str = "learnedMemory.training.enabled";

fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let base = common::isolate_process();
    ONCE.call_once(|| {
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
    });
}

fn key(id: &str, secret: &str, write: bool, admin: bool) -> ApiKey {
    common::api_key(id, secret, "alpha", write, admin)
}

/// The machine file `ax_settings` writes in this process.
fn machine_config() -> Value {
    let path = common::isolate_process()
        .join("home")
        .join(".ax")
        .join("config.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}))
}

/// One project, alpha, with a context, a write and an admin key.
async fn fixture() -> (tempfile::TempDir, Router) {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let alpha: Project = common::indexed_project(dir.path(), "alpha").await;
    let mut config: RemoteConfig = common::remote_config(
        vec![alpha],
        vec![
            key("ctx", CONTEXT_KEY, false, false),
            key("wr", WRITE_KEY, true, false),
            key("adm", ADMIN_KEY, true, true),
        ],
    );
    config.validate().unwrap();
    let config = Arc::new(config);
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        common::signing().jwks.clone(),
        reqwest::Client::new(),
    );
    (dir, router(RemoteState::new(config, verifier)))
}

/// One `tools/call` over remote MCP in a fresh session.
async fn mcp_call(app: &Router, secret: &str, tool: &str, args: Value) -> (StatusCode, Value) {
    let (status, headers, body) = common::post(
        app,
        "alpha",
        Some(secret),
        None,
        common::initialize_request("p13-settings-test"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .expect("session id")
        .to_owned();
    let (status, _, body) = common::post(
        app,
        "alpha",
        Some(secret),
        Some(&session),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":tool,"arguments":args}}),
    )
    .await;
    (status, body)
}

/// One request on the generic REST route; `body` is sent as JSON with `POST`.
async fn rest(app: &Router, path: &str, secret: &str, body: Option<Value>) -> (StatusCode, Value) {
    let builder = Request::builder()
        .uri(path)
        .header("authorization", format!("Bearer {secret}"));
    let request = match body {
        Some(body) => builder
            .method("POST")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        None => builder.method("GET").body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A successful tool reply; its `structuredContent`.
fn answer(what: &str, status: StatusCode, body: &Value) -> Value {
    assert_eq!(status, StatusCode::OK, "{what}: {body}");
    assert_ne!(body["result"]["isError"], json!(true), "{what}: {body}");
    body["result"]["structuredContent"].clone()
}

/// The admin log rows of alpha with `event`, read with the admin key.
async fn log_rows(app: &Router, event: &str) -> Vec<Value> {
    let (status, body) = mcp_call(
        app,
        ADMIN_KEY,
        "ax_admin",
        json!({"action": "log", "event": event, "limit": 200}),
    )
    .await;
    answer("ax_admin log", status, &body)["rows"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[tokio::test]
async fn the_admin_grant_switches_learned_memory_on_and_the_log_names_the_keys_only() {
    let (_dir, app) = fixture().await;
    let (status, body) = mcp_call(&app, ADMIN_KEY, "ax_settings", json!({})).await;
    let before = answer("get", status, &body);
    assert_eq!(
        before["status"]["modules"]["learnedMemory"]["enabled"],
        json!(false),
        "{before}"
    );
    for key in [LAYER, LEARNED] {
        let row = before["schema"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == key)
            .unwrap_or_else(|| panic!("{key} row: {before}"));
        assert_eq!(row["scope"], "machine", "{row}");
        assert_eq!(row["group"], "learned", "{row}");
    }

    let (status, body) = mcp_call(
        &app,
        ADMIN_KEY,
        "ax_settings",
        json!({"action": "set", "values": {LAYER: true, LEARNED: true}}),
    )
    .await;
    let set = answer("set", status, &body);
    assert_eq!(set["changed"], json!([LAYER, LEARNED]), "{set}");
    let machine = machine_config();
    assert_eq!(
        machine["memoryProviders"]["enabled"],
        json!(true),
        "{machine}"
    );
    assert_eq!(
        machine["memoryProviders"]["providers"]["learned"],
        json!(true),
        "{machine}"
    );

    // The gate the knowledge code reads is open now, and the settings
    // answer reports it from that gate.
    let (status, body) = mcp_call(&app, ADMIN_KEY, "ax_settings", json!({})).await;
    let after = answer("get", status, &body);
    assert_eq!(
        after["status"]["modules"]["learnedMemory"]["enabled"],
        json!(true),
        "{after}"
    );
    let (status, body) = mcp_call(
        &app,
        ADMIN_KEY,
        "ax_learned_memory",
        json!({"action": "status"}),
    )
    .await;
    assert_eq!(
        answer("status", status, &body)["enabled"],
        json!(true),
        "{body}"
    );

    // One admin-log row: the keys, never the values.
    let rows = log_rows(&app, "settings.set").await;
    let row = rows
        .iter()
        .find(|row| row["details"]["keys"] == json!([LAYER, LEARNED]))
        .unwrap_or_else(|| panic!("a settings.set row with the keys: {rows:?}"));
    assert_eq!(row["subjectType"], "settings", "{row}");
    assert_eq!(row["subject"], "alpha", "{row}");
    assert_eq!(row["details"]["project"], "alpha", "{row}");
    assert_eq!(row["details"]["action"], "set", "{row}");
    assert_eq!(row["details"]["via"], "remote-mcp", "{row}");
    assert!(!row["details"].to_string().contains("true"), "{row}");

    // REST reads the same log as MCP (the generic route, admin grant).
    let (status, body) = mcp_call(
        &app,
        ADMIN_KEY,
        "ax_admin",
        json!({"action": "log", "event": "settings.set"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, over_rest) = rest(
        &app,
        "/v1/projects/alpha/tools/ax_admin?action=log&event=settings.set",
        ADMIN_KEY,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{over_rest}");
    assert_eq!(over_rest, tools_rest::success_body(&body["result"]));
}

#[tokio::test]
async fn context_and_write_grants_cannot_switch_it_over_mcp_or_rest() {
    let (_dir, app) = fixture().await;
    let denied_before = log_rows(&app, "settings.denied").await.len();
    let change = json!({"action": "set", "values": {TRAINING: true}});
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        let (status, mcp) = mcp_call(&app, secret, "ax_settings", change.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{mcp}");
        assert_eq!(mcp["error"], "Tool is unavailable remotely", "{mcp}");
        let (status, body) = rest(
            &app,
            "/v1/projects/alpha/tools/ax_settings",
            secret,
            Some(change.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["error"]["code"], "unauthorised", "{body}");
        assert_eq!(body["error"]["message"], mcp["error"], "{body}");
        // Reading the settings needs the admin grant as well.
        let (status, _) = mcp_call(&app, secret, "ax_settings", json!({})).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    assert_ne!(
        machine_config().pointer("/learnedMemory/training/enabled"),
        Some(&json!(true)),
        "a refused change wrote nothing"
    );

    // Each refused change left one `settings.denied` row (two credentials,
    // two transports): the action and the project, no key and no value.
    let rows = log_rows(&app, "settings.denied").await;
    assert!(rows.len() >= denied_before + 4, "{rows:?}");
    for row in &rows {
        assert_eq!(row["subjectType"], "settings", "{row}");
        assert_eq!(row["details"]["project"], "alpha", "{row}");
        assert_eq!(row["details"]["action"], "set", "{row}");
        assert!(row["details"].get("keys").is_none(), "{row}");
        assert!(!row["details"].to_string().contains(TRAINING), "{row}");
    }
}

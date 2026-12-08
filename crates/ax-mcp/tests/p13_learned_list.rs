//! P13-R09 (AX-SPEC-INTELLIGENCE-001 P13.C, plan decision 4): a reader
//! without the admin grant pages the derived records of learned memory with
//! the read action `list`, over remote MCP and the generic REST route alike,
//! and gets `prohibited` while learned memory is off.
//!
//! Learned memory is switched on in the machine file of this test process
//! (`<isolated home>/.ax/config.json`). That file is shared by every test of
//! this binary, so this binary holds one test, which starts with it off.
mod common;

use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{ApiKey, Project, RemoteConfig},
    server::{router, RemoteState},
    tools_rest,
};
use ax_mcp::tools::{reply_error_code, ErrorCode};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use tower::ServiceExt;

const CONTEXT_KEY: &str = "p13-list-context-key";
const WRITE_KEY: &str = "p13-list-write-key";
const ADMIN_KEY: &str = "p13-list-admin-key";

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

/// The machine file the learned-memory gate reads in this process.
fn machine_config() -> std::path::PathBuf {
    common::isolate_process()
        .join("home")
        .join(".ax")
        .join("config.json")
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

async fn open(app: &Router, secret: &str) -> String {
    let (status, headers, body) = common::post(
        app,
        "alpha",
        Some(secret),
        None,
        common::initialize_request("p13-list-test"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .expect("session id")
        .to_owned()
}

/// One `tools/call` over remote MCP in a fresh session.
async fn mcp_call(app: &Router, secret: &str, tool: &str, args: Value) -> (StatusCode, Value) {
    let session = open(app, secret).await;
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

/// The tool names `tools/list` offers `secret`.
async fn listed(app: &Router, secret: &str) -> Vec<String> {
    let session = open(app, secret).await;
    let (status, _, body) = common::post(
        app,
        "alpha",
        Some(secret),
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect()
}

/// `GET` on the generic REST route.
async fn rest_get(app: &Router, path: &str, secret: &str) -> (StatusCode, Value) {
    let request = Request::get(path)
        .header("authorization", format!("Bearer {secret}"))
        .body(Body::empty())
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

#[tokio::test]
async fn a_reader_pages_derived_records_and_is_refused_while_off() {
    let (_dir, app) = fixture().await;
    assert!(
        !machine_config().exists(),
        "learned memory starts off in this process"
    );

    // Off: `list` answers `prohibited` to a reader, as every gated read
    // does, and the tool is not offered to it (P12-R07 F03).
    let (status, body) = mcp_call(
        &app,
        CONTEXT_KEY,
        "ax_learned_memory",
        json!({"action": "list"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        reply_error_code("ax_learned_memory", &body["result"]),
        Some(ErrorCode::Prohibited),
        "{body}"
    );
    let (status, rest) = rest_get(
        &app,
        "/v1/projects/alpha/tools/ax_learned_memory?action=list",
        CONTEXT_KEY,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{rest}");
    assert_eq!(rest["error"]["code"], "prohibited", "{rest}");
    assert!(!listed(&app, CONTEXT_KEY)
        .await
        .contains(&"ax_learned_memory".to_owned()));

    // Three decisions to derive records from, written by the write key.
    for (title, body) in [
        ("Billing currency", "Invoices are issued monthly in euros."),
        (
            "Release day",
            "Releases go out on Tuesdays after the review.",
        ),
        ("Log retention", "Request logs are kept for thirty days."),
    ] {
        let (status, reply) = mcp_call(
            &app,
            WRITE_KEY,
            "ax_remember",
            json!({"kind": "decision", "title": title, "body": body}),
        )
        .await;
        answer("ax_remember", status, &reply);
    }

    // The machine switches learned memory on; the admin consolidates.
    std::fs::create_dir_all(machine_config().parent().unwrap()).unwrap();
    std::fs::write(
        machine_config(),
        json!({"memoryProviders": {"enabled": true, "providers": {"learned": true}}}).to_string(),
    )
    .unwrap();
    let (status, body) = mcp_call(
        &app,
        ADMIN_KEY,
        "ax_learned_memory",
        json!({"action": "consolidate"}),
    )
    .await;
    answer("consolidate", status, &body);

    // On: the reader is offered the tool and pages the records one by one.
    assert!(listed(&app, CONTEXT_KEY)
        .await
        .contains(&"ax_learned_memory".to_owned()));
    let mut seen: Vec<String> = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..50 {
        let mut args = json!({"action": "list", "limit": 1});
        if let Some(after) = &after {
            args["after"] = json!(after);
        }
        let (status, body) = mcp_call(&app, CONTEXT_KEY, "ax_learned_memory", args).await;
        let page = answer("list", status, &body);
        assert_eq!(page["limit"], json!(1), "{page}");
        assert_eq!(page["hidden"], json!(0), "{page}");
        let records = page["records"].as_array().expect("records");
        assert!(records.len() <= 1, "{page}");
        for record in records {
            let id = record["knowledge_id"].as_str().expect("an id").to_owned();
            assert!(record["statement"].is_string(), "{record}");
            seen.push(id);
        }
        // The same page over REST `GET`: the same answer (T7, P12.D).
        let mut query = "action=list&limit=1".to_owned();
        if let Some(after) = &after {
            query.push_str(&format!("&after={after}"));
        }
        let (status, rest) = rest_get(
            &app,
            &format!("/v1/projects/alpha/tools/ax_learned_memory?{query}"),
            CONTEXT_KEY,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{rest}");
        assert_eq!(rest, tools_rest::success_body(&body["result"]), "{query}");
        match page["next"].as_str() {
            Some(next) => after = Some(next.to_owned()),
            None => break,
        }
    }
    assert!(seen.len() >= 2, "more than one page: {seen:?}");
    let unique: BTreeSet<&String> = seen.iter().collect();
    assert_eq!(unique.len(), seen.len(), "no record twice: {seen:?}");
    let mut sorted = seen.clone();
    sorted.sort();
    assert_eq!(seen, sorted, "pages follow the record ids");

    // The reader still cannot run an admin action (P12 decision 6).
    let (status, body) = mcp_call(
        &app,
        CONTEXT_KEY,
        "ax_learned_memory",
        json!({"action": "consolidate"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "Tool is unavailable remotely");
}

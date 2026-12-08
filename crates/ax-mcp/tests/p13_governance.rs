//! P13-R09 (AX-SPEC-INTELLIGENCE-001 P13.G, P13-AC06, plan decision 6): the
//! governance view (`ax_admin` `governance`) of a project that opts in.
//!
//! - Remote MCP, REST `POST` and REST `GET` give the same answer.
//! - Pink Gate is PAUSED from code whatever the state file says; a file
//!   that says otherwise only adds warnings.
//! - There is no write path: the registry marks every action as a read, an
//!   unknown action is `invalid`, and the state file is never changed.
//! - Without `governance.stateFile` the view is `disabled` (ADR-010), and
//!   only the admin grant reads it, alike over MCP and REST (T7).
mod common;

use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{ApiKey, Project, RemoteConfig},
    server::{router, RemoteState},
    tools_rest,
};
use ax_remote_client::capability;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const ADMIN_KEY: &str = "p13-governance-admin-key";
const CONTEXT_KEY: &str = "p13-governance-context-key";
const BETA_ADMIN_KEY: &str = "p13-governance-beta-admin-key";
const STATE_FILE: &str = "gov/state.json";

fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let base = common::isolate_process();
    ONCE.call_once(|| {
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
    });
}

/// The state file: one phase, two owner decisions and a Pink Gate that is
/// not paused.
fn state_file() -> Value {
    json!({
        "phases": {
            "P13": {
                "title": "AX Admin",
                "status": "IMPLEMENTED",
                "steps": {"A": "IMPLEMENTED", "G": "IMPLEMENTED"},
                "owner_decisions": ["OD-35"]
            }
        },
        "owner_decisions": ["OD-26", "OD-35"],
        "pink_gate": {
            "status": "ACTIVE",
            "threshold": 0.9,
            "scoring_enabled": true,
            "automatic_activation": true
        }
    })
}

/// alpha opts in with `governance.stateFile`; beta does not.
async fn fixture() -> (tempfile::TempDir, Router, std::path::PathBuf) {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let alpha: Project = common::indexed_project(dir.path(), "alpha").await;
    let beta: Project = common::indexed_project(dir.path(), "beta").await;
    let ax_json = alpha.root.join("ax.json");
    let mut config: Value = std::fs::read_to_string(&ax_json)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    config["governance"] = json!({"stateFile": STATE_FILE});
    std::fs::write(&ax_json, serde_json::to_string_pretty(&config).unwrap()).unwrap();
    let state = alpha.root.join(STATE_FILE);
    std::fs::create_dir_all(state.parent().unwrap()).unwrap();
    std::fs::write(&state, serde_json::to_string_pretty(&state_file()).unwrap()).unwrap();
    let keys: Vec<ApiKey> = vec![
        common::api_key("adm", ADMIN_KEY, "alpha", true, true),
        common::api_key("ctx", CONTEXT_KEY, "alpha", false, false),
        common::api_key("badm", BETA_ADMIN_KEY, "beta", true, true),
    ];
    let mut config: RemoteConfig = common::remote_config(vec![alpha, beta], keys);
    config.validate().unwrap();
    let config = Arc::new(config);
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        common::signing().jwks.clone(),
        reqwest::Client::new(),
    );
    (dir, router(RemoteState::new(config, verifier)), state)
}

/// One `tools/call` on `project` over remote MCP in a fresh session.
async fn mcp_call(
    app: &Router,
    project: &str,
    secret: &str,
    tool: &str,
    args: Value,
) -> (StatusCode, Value) {
    let (status, headers, body) = common::post(
        app,
        project,
        Some(secret),
        None,
        common::initialize_request("p13-governance-test"),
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
        project,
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

#[tokio::test]
async fn mcp_and_rest_give_the_same_governance_answer_with_pink_gate_paused() {
    let (_dir, app, state) = fixture().await;
    let before = std::fs::read(&state).unwrap();
    let args = json!({"action": "governance"});
    let (status, mcp) = mcp_call(&app, "alpha", ADMIN_KEY, "ax_admin", args.clone()).await;
    assert_eq!(status, StatusCode::OK, "{mcp}");
    assert_ne!(mcp["result"]["isError"], json!(true), "{mcp}");
    let answer = &mcp["result"]["structuredContent"];
    assert_eq!(answer["state"], "enabled", "{answer}");
    assert_eq!(answer["stateFile"], STATE_FILE, "{answer}");
    assert_eq!(answer["phases"][0]["id"], "P13", "{answer}");
    assert_eq!(answer["ownerDecisions"], json!(["OD-26", "OD-35"]));
    // From code, whatever the file says (AC06).
    assert_eq!(
        answer["pinkGate"],
        json!({"status": "PAUSED", "threshold": null, "scoringEnabled": false, "automaticActivation": false, "automaticCorrectiveRounds": false})
    );
    let warnings = answer["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 4, "{warnings:?}");

    let expected = tools_rest::success_body(&mcp["result"]);
    let (status, posted) = rest(
        &app,
        "/v1/projects/alpha/tools/ax_admin",
        ADMIN_KEY,
        Some(args),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{posted}");
    assert_eq!(posted, expected, "POST");
    // A read: `GET` runs it too.
    let (status, got) = rest(
        &app,
        "/v1/projects/alpha/tools/ax_admin?action=governance",
        ADMIN_KEY,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert_eq!(got, expected, "GET");
    assert_eq!(std::fs::read(&state).unwrap(), before, "only read");
}

#[tokio::test]
async fn the_governance_view_has_no_write_path() {
    let (_dir, app, state) = fixture().await;
    let before = std::fs::read(&state).unwrap();
    // The registry: a read-only tool whose every action reads.
    let cap = capability::get("ax_admin").expect("registered");
    assert!(matches!(cap.action_writes, capability::ActionWrites::Never));
    assert!(cap.actions.iter().all(|a| !a.writes_state()));
    let names: Vec<&str> = cap.actions.iter().map(|a| a.name).collect();
    assert_eq!(names, ["log", "governance"]);
    // Nothing else is an action: not over MCP, not over REST.
    for action in ["set", "activate", "pink_gate", "write"] {
        let args = json!({"action": action, "pinkGate": {"status": "ACTIVE"}});
        let (status, mcp) = mcp_call(&app, "alpha", ADMIN_KEY, "ax_admin", args.clone()).await;
        assert_eq!(status, StatusCode::OK, "{mcp}");
        assert_eq!(mcp["result"]["isError"], json!(true), "{action}: {mcp}");
        assert_eq!(
            ax_mcp::tools::reply_error_code("ax_admin", &mcp["result"]),
            Some(ax_mcp::tools::ErrorCode::Invalid),
            "{action}: {mcp}"
        );
        let (status, body) = rest(
            &app,
            "/v1/projects/alpha/tools/ax_admin",
            ADMIN_KEY,
            Some(args),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{action}: {body}");
        assert_eq!(body["error"]["code"], "invalid", "{action}: {body}");
    }
    // The answer after all of that is still PAUSED, and the file unchanged.
    let (_, mcp) = mcp_call(
        &app,
        "alpha",
        ADMIN_KEY,
        "ax_admin",
        json!({"action": "governance"}),
    )
    .await;
    assert_eq!(
        mcp["result"]["structuredContent"]["pinkGate"]["status"],
        "PAUSED"
    );
    assert_eq!(std::fs::read(&state).unwrap(), before);
}

#[tokio::test]
async fn without_the_setting_it_is_disabled_and_only_the_admin_grant_reads_it() {
    let (_dir, app, _) = fixture().await;
    let (status, body) = mcp_call(
        &app,
        "beta",
        BETA_ADMIN_KEY,
        "ax_admin",
        json!({"action": "governance"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let answer = &body["result"]["structuredContent"];
    assert_eq!(answer["state"], "disabled", "{answer}");
    assert!(
        answer["reason"]
            .as_str()
            .is_some_and(|r| r.contains("ADR-010")),
        "{answer}"
    );
    assert_eq!(answer["phases"], json!([]));
    assert_eq!(answer["pinkGate"]["status"], "PAUSED");

    // A context key: the same refusal over MCP and REST.
    let args = json!({"action": "governance"});
    let (status, mcp) = mcp_call(&app, "alpha", CONTEXT_KEY, "ax_admin", args.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{mcp}");
    let (rest_status, body) = rest(
        &app,
        "/v1/projects/alpha/tools/ax_admin",
        CONTEXT_KEY,
        Some(args),
    )
    .await;
    assert_eq!(rest_status, status, "{body}");
    assert_eq!(body["error"]["code"], "unauthorised", "{body}");
    assert_eq!(body["error"]["message"], mcp["error"], "{body}");
    assert!(!body.to_string().contains("OD-35"), "{body}");
}

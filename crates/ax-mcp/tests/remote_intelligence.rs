//! The REST routes of AX Intelligence on the remote server (spec K3).
#![cfg(feature = "intelligence")]

mod common;

use std::sync::Arc;

use ax_mcp::remote::auth::TokenVerifier;
use ax_mcp::remote::server::{router, RemoteState};
use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

const CONTEXT_KEY: &str = "ctx-key-0123456789";
const WRITE_KEY: &str = "write-key-0123456789";
const ADMIN_KEY: &str = "admin-key-0123456789";
const BETA_ADMIN_KEY: &str = "beta-admin-key-0123456789";
const CANARY: &str = "sk-CANARY-1a2b3c4d5e6f7a8b9c0d";

async fn fixture() -> (tempfile::TempDir, Router) {
    let base = common::isolate_process();
    std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
    std::env::set_var("AX_INTELLIGENCE_SECRET_STORE", "memory");
    let dir = tempfile::tempdir().unwrap();
    let alpha = common::indexed_project(dir.path(), "alpha").await;
    let beta = common::indexed_project(dir.path(), "beta").await;
    let mut config = common::remote_config(
        vec![alpha, beta],
        vec![
            common::api_key("ctx", CONTEXT_KEY, "alpha", false, false),
            common::api_key("wr", WRITE_KEY, "alpha", true, false),
            common::api_key("adm", ADMIN_KEY, "alpha", true, true),
            common::api_key("badm", BETA_ADMIN_KEY, "beta", true, true),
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

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(bearer) = bearer {
        request = request.header("authorization", format!("Bearer {bearer}"));
    }
    let request = match body {
        Some(body) => request
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => request.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap();
    let value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, value)
}

#[tokio::test]
async fn k3_routes_need_an_admin_grant_on_that_project() {
    let (_dir, app) = fixture().await;
    let path = "/v1/projects/alpha/intelligence/status";
    assert_eq!(
        call(&app, "GET", path, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, "GET", path, Some("wrong-key"), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    for key in [CONTEXT_KEY, WRITE_KEY] {
        let (status, body) = call(&app, "GET", path, Some(key), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{key}");
        assert_eq!(body["error"]["code"], "permission_denied");
    }
    let (status, _) = call(&app, "GET", path, Some(BETA_ADMIN_KEY), None).await;
    assert_ne!(
        status,
        StatusCode::OK,
        "an admin of another project is not one of this project"
    );
    let (status, body) = call(&app, "GET", path, Some(ADMIN_KEY), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (body["enabled"].clone(), body["level"].clone()),
        (json!(false), json!(0))
    );
}

#[tokio::test]
async fn k3_the_same_json_as_the_tool_with_get_for_reads_and_post_for_changes() {
    let (_dir, app) = fixture().await;
    let base = "/v1/projects/alpha/intelligence";
    let (status, body) = call(
        &app,
        "GET",
        &format!("{base}/budget_set"),
        Some(ADMIN_KEY),
        None,
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (StatusCode::METHOD_NOT_ALLOWED, json!("method_not_allowed"))
    );
    let (status, body) = call(
        &app,
        "POST",
        &format!("{base}/budget_set"),
        Some(ADMIN_KEY),
        Some(json!({"limit": 10})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["budgets"][0]["limit"], 10.0);
    let (status, body) = call(
        &app,
        "GET",
        &format!("{base}/budget_status"),
        Some(ADMIN_KEY),
        None,
    )
    .await;
    assert_eq!(
        (status, body["budgets"][0]["currency"].clone()),
        (StatusCode::OK, json!("EUR"))
    );
    let (status, body) = call(&app, "POST", &format!("{base}/context_analyse"), Some(ADMIN_KEY), Some(json!({"task": "fix login", "blocks": [{"id": "r", "class": "mandatory", "text": "CRITICAL x"}, {"id": "m", "text": "the login handler"}]}))).await;
    assert_eq!(
        (status, body["relevant_context_ids"].clone()),
        (StatusCode::OK, json!(["r", "m"]))
    );
    let (status, body) = call(
        &app,
        "GET",
        &format!("{base}/usage?limit=1&cursor=0"),
        Some(ADMIN_KEY),
        None,
    )
    .await;
    assert_eq!((status, body["total"].clone()), (StatusCode::OK, json!(0)));
}

#[tokio::test]
async fn k3_errors_share_one_shape_and_a_status_that_fits() {
    let (_dir, app) = fixture().await;
    let base = "/v1/projects/alpha/intelligence";
    let (status, body) = call(
        &app,
        "GET",
        &format!("{base}/launch_missiles"),
        Some(ADMIN_KEY),
        None,
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (StatusCode::NOT_FOUND, json!("not_found"))
    );
    let (status, body) = call(
        &app,
        "POST",
        &format!("{base}/set_level"),
        Some(ADMIN_KEY),
        Some(json!({"level": 9})),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (StatusCode::BAD_REQUEST, json!("config_invalid"))
    );
    let (status, body) = call(
        &app,
        "POST",
        &format!("{base}/status"),
        Some(ADMIN_KEY),
        Some(json!([1, 2])),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (StatusCode::BAD_REQUEST, json!("config_invalid"))
    );
    // A credential value is never accepted, not even by an admin.
    let (status, body) = call(
        &app,
        "POST",
        &format!("{base}/credential_set"),
        Some(ADMIN_KEY),
        Some(json!({"name": "work", "value": CANARY})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!body.to_string().contains("CANARY"));
    let (status, body) = call(
        &app,
        "POST",
        &format!("{base}/provider_add"),
        Some(ADMIN_KEY),
        Some(json!({"name": "p", "type": "openai", "credentialRef": CANARY})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!body.to_string().contains("CANARY"), "{body}");
    for (status, body) in [
        call(
            &app,
            "GET",
            &format!("{base}/launch_missiles"),
            Some(ADMIN_KEY),
            None,
        )
        .await,
        call(
            &app,
            "POST",
            &format!("{base}/set_level"),
            Some(ADMIN_KEY),
            Some(json!({"level": 9})),
        )
        .await,
    ] {
        assert!(!status.is_success());
        assert!(
            body["error"]["code"].is_string() && body["error"]["message"].is_string(),
            "{body}"
        );
    }
}

#[tokio::test]
async fn k3_the_openapi_document_lists_every_action_and_nothing_else() {
    let (_dir, app) = fixture().await;
    let (status, doc) = call(&app, "GET", "/v1/openapi/intelligence.json", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(doc["openapi"], "3.1.0");
    let path = &doc["paths"]["/v1/projects/{project}/intelligence/{action}"];
    let enum_of = |method: &str| -> Vec<String> {
        path[method]["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "action")
            .unwrap()["schema"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect()
    };
    let (reads, writes) = ax_mcp::remote::intelligence_rest::actions();
    assert_eq!(
        enum_of("get"),
        reads.iter().map(|s| s.to_string()).collect::<Vec<_>>()
    );
    let mut all: Vec<String> = reads
        .iter()
        .chain(writes.iter())
        .map(|s| s.to_string())
        .collect();
    assert_eq!(enum_of("post"), all);
    assert!(!all.contains(&"credential_set".to_string()));
    // Every listed action is answered by a route (not 404), and nothing outside the list is.
    all.sort();
    for action in &all {
        let method = if writes.contains(&action.as_str()) {
            "POST"
        } else {
            "GET"
        };
        let body = (method == "POST").then(|| json!({}));
        let (status, answer) = call(
            &app,
            method,
            &format!("/v1/projects/alpha/intelligence/{action}"),
            Some(ADMIN_KEY),
            body,
        )
        .await;
        assert_ne!(status, StatusCode::NOT_FOUND, "{action}: {answer}");
        assert_ne!(status, StatusCode::METHOD_NOT_ALLOWED, "{action}");
    }
    assert!(doc["components"]["schemas"]["Error"].is_object());
}

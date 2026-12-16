//! The generic REST surface of the remote host (AX-SPEC-INTELLIGENCE-001
//! P12.D and P12.F, plan P12 decisions 4, 5 and 8; round P12-R06):
//! `GET|POST /v1/projects/{project}/tools/{tool}`, the capabilities route
//! and `/v1/openapi.json`, against the remote MCP route of the same host.
//!
//! - the same call over remote MCP and REST gives the same result, and the
//!   same refusal (threat T7: no grant, client scope, an admin-only action
//!   of a non-admin);
//! - the adapter's own answers: 405 for a write over `GET`, typed query
//!   arguments, 415 and 400 bodies, 404 `unsupported` for a tool no remote
//!   host serves, an unknown tool, and a tool with a dedicated route;
//! - continuity: `Idempotency-Key` → `operationId` (replay writes once, a
//!   conflicting key is 400), chat-id aliases from an MCP chat;
//! - discovery: the `caller` block, the OpenAPI document of this build;
//! - a deferred learned-memory action is 501 `unsupported`;
//! - P12-R06 F3: a REST call does not change the client of the engine its
//!   MCP traffic shares;
//! - P12-C01: REST answers the full result (F01), HEAD never writes (F02),
//!   an operation that is not built is `unsupported` for every caller
//!   (F04), a `sessionId` a tool declares is its own argument (F05), a key
//!   reused for another request is 409 (F06), and the host enforces a
//!   transports setting that forbids REST (F13, OD-31).
mod common;

use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{ApiKey, Project, RemoteConfig},
    server::{router, RemoteState},
    tools_rest,
};
use ax_remote_client::capability::{self as registry, CAPABILITIES_ROUTE, OPENAPI_ROUTE};
use axum::{
    body::{to_bytes, Body},
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use tower::ServiceExt;

const CONTEXT_KEY: &str = "rest-context-key";
const WRITE_KEY: &str = "rest-write-key";
const ADMIN_KEY: &str = "rest-admin-key";
const BETA_KEY: &str = "rest-beta-key";

/// Whether a registry feature is built into this test binary.
fn built(feature: &str) -> bool {
    match feature {
        "intelligence" => cfg!(feature = "intelligence"),
        "replication" => cfg!(feature = "replication"),
        "orchestration" => cfg!(feature = "orchestration"),
        other => panic!("the registry names an unknown feature {other}"),
    }
}

fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let base = common::isolate_process();
    ONCE.call_once(|| {
        // Members, clients and tokens of these tests stay out of the real
        // ~/.ax/global.db.
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
    });
}

fn key(id: &str, secret: &str, project: &str, write: bool, admin: bool) -> ApiKey {
    common::api_key(id, secret, project, write, admin)
}

/// Two projects. On alpha, "ann" may write and "alpha" is an admin subject.
async fn fixture() -> (tempfile::TempDir, Router) {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let mut alpha: Project = common::indexed_project(dir.path(), "alpha").await;
    alpha.subjects.push("ann".into());
    alpha.write_subjects.push("ann".into());
    alpha.admin_subjects = vec!["alpha".into()];
    let beta = common::indexed_project(dir.path(), "beta").await;
    let mut config: RemoteConfig = common::remote_config(
        vec![alpha, beta],
        vec![
            key("ctx", CONTEXT_KEY, "alpha", false, false),
            key("wr", WRITE_KEY, "alpha", true, false),
            key("adm", ADMIN_KEY, "alpha", true, true),
            key("beta", BETA_KEY, "beta", false, false),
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

/// The body of a response as JSON (`Null` when empty, a string when not JSON).
async fn read(response: axum::response::Response) -> (StatusCode, HeaderMap, Value) {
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

/// One REST request. `body` is sent as given, with the headers given only.
async fn rest(
    app: &Router,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(bearer) = bearer {
        request = request.header("authorization", format!("Bearer {bearer}"));
    }
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let body = body.map(str::to_owned).unwrap_or_default();
    read(
        app.clone()
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap(),
    )
    .await
}

/// `POST /v1/projects/alpha/tools/{tool}` with a JSON body.
async fn post_tool(
    app: &Router,
    tool: &str,
    bearer: &str,
    extra: &[(&str, &str)],
    args: Value,
) -> (StatusCode, HeaderMap, Value) {
    let mut headers = vec![("content-type", "application/json")];
    headers.extend_from_slice(extra);
    rest(
        app,
        "POST",
        &format!("/v1/projects/alpha/tools/{tool}"),
        Some(bearer),
        &headers,
        Some(&args.to_string()),
    )
    .await
}

/// A legacy MCP session on `project` for `secret`.
async fn open(app: &Router, project: &str, secret: &str) -> String {
    let (status, headers, body) = common::post(
        app,
        project,
        Some(secret),
        None,
        common::initialize_request("rest-tools-test"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .expect("session id")
        .to_owned()
}

/// One `tools/call` over the remote MCP route, in a fresh legacy session.
async fn mcp_call(app: &Router, secret: &str, tool: &str, args: Value) -> (StatusCode, Value) {
    let session = open(app, "alpha", secret).await;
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

/// An MCP tool reply in the shape the REST route answers with: its
/// `structuredContent` plus the reply text (P12-R07 F01), or
/// `{"text": ...}` when it has none.
fn as_rest(result: &Value) -> Value {
    tools_rest::success_body(result)
}

/// The text of an MCP tool reply.
fn reply_text(result: &Value) -> String {
    let text: Vec<&str> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part["text"].as_str())
        .collect();
    text.join("\n")
}

/// The reply text a REST body carries: `contentText` when the tool has a
/// `text` field of its own that differs, else `text`.
fn rest_text(body: &Value) -> &str {
    body["contentText"]
        .as_str()
        .or_else(|| body["text"].as_str())
        .unwrap_or("")
}

/// The ADR-002 code of a REST error body.
fn code(body: &Value) -> &str {
    body["error"]["code"].as_str().unwrap_or("")
}

fn message(body: &Value) -> &str {
    body["error"]["message"].as_str().unwrap_or("")
}

/// A transport refusal of the MCP route and of REST are the same: the same
/// status and the same message; REST adds its ADR-002 code.
fn assert_same_refusal(
    what: &str,
    mcp: (StatusCode, &Value),
    rest: (StatusCode, &Value),
    expected: &str,
) {
    assert_eq!(mcp.0, rest.0, "{what}: MCP {} REST {}", mcp.1, rest.1);
    let mcp_message = mcp.1["error"].as_str().unwrap_or_else(|| {
        panic!("{what}: the MCP refusal has no message: {}", mcp.1);
    });
    assert_eq!(mcp_message, message(rest.1), "{what}");
    assert_eq!(code(rest.1), expected, "{what}: {}", rest.1);
}

// ---------------------------------------------------------------------------
// Same result, same refusal (T7)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_same_call_over_mcp_and_rest_gives_the_same_result() {
    let (_dir, app) = fixture().await;
    let args = json!({"action": "status"});
    let (status, mcp) = mcp_call(&app, CONTEXT_KEY, "ax_learned_memory", args.clone()).await;
    assert_eq!(status, StatusCode::OK, "{mcp}");
    assert_ne!(mcp["result"]["isError"], json!(true), "{mcp}");
    let expected = as_rest(&mcp["result"]);
    assert!(
        expected.to_string().contains("Learned memory is off"),
        "{expected}"
    );

    let (status, _, body) = post_tool(&app, "ax_learned_memory", CONTEXT_KEY, &[], args).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, expected, "POST");

    // A read-only call over GET, with the arguments in the query string.
    let (status, _, body) = rest(
        &app,
        "GET",
        "/v1/projects/alpha/tools/ax_learned_memory?action=status",
        Some(CONTEXT_KEY),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, expected, "GET");
}

#[tokio::test]
async fn a_caller_without_a_grant_on_the_project_is_refused_alike() {
    let (_dir, app) = fixture().await;
    // The beta key holds no grant on alpha.
    let (status, _, mcp) = common::post(
        &app,
        "alpha",
        Some(BETA_KEY),
        None,
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ax_learned_memory","arguments":{"action":"status"}}}),
    )
    .await;
    let (rest_status, headers, body) = post_tool(
        &app,
        "ax_learned_memory",
        BETA_KEY,
        &[],
        json!({"action": "status"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{mcp}");
    assert_same_refusal(
        "no grant",
        (status, &mcp),
        (rest_status, &body),
        "unauthorised",
    );
    assert!(
        headers.get("www-authenticate").is_some(),
        "the challenge is kept"
    );

    // Without a token at all: 401 on both, before any tool runs.
    let (status, _, mcp) = common::post(
        &app,
        "alpha",
        None,
        None,
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ax_status","arguments":{}}}),
    )
    .await;
    let (rest_status, _, body) = rest(
        &app,
        "GET",
        "/v1/projects/alpha/tools/ax_status",
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_same_refusal(
        "no token",
        (status, &mcp),
        (rest_status, &body),
        "unauthenticated",
    );
}

/// An admin-only action by a caller without the admin grant (threat T7):
/// the same 403 over MCP and REST, and nothing runs.
#[tokio::test]
async fn an_admin_only_action_of_a_non_admin_is_refused_alike() {
    let (_dir, app) = fixture().await;
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        for (tool, args) in [
            ("ax_learned_memory", json!({"action": "consolidate"})),
            ("ax_learned_memory", json!({"action": "dataset_build"})),
            ("ax_files", json!({})),
            ("ax_sync", json!({})),
        ] {
            let (status, mcp) = mcp_call(&app, secret, tool, args.clone()).await;
            let (rest_status, _, body) = post_tool(&app, tool, secret, &[], args.clone()).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{tool} {args}: {mcp}");
            assert_same_refusal(
                &format!("{tool} {args}"),
                (status, &mcp),
                (rest_status, &body),
                "unauthorised",
            );
        }
    }
}

/// OD-40 (MRG-F02): `ax_answer` `backend` and `test` change or run the
/// answer CLI of the whole host, so over remote MCP and REST they need the
/// admin grant: a read or write credential gets the same 403 `unauthorised`
/// on both transports, and nothing runs. An admin reaches the action on
/// both. The other actions keep any project grant.
#[tokio::test]
async fn answer_backend_and_test_are_admin_only_on_both_transports() {
    let (_dir, app) = fixture().await;
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        for args in [
            json!({"action": "backend", "backend": "codex"}),
            json!({"action": "test", "backend": "codex"}),
        ] {
            let (status, mcp) = mcp_call(&app, secret, "ax_answer", args.clone()).await;
            let (rest_status, _, body) =
                post_tool(&app, "ax_answer", secret, &[], args.clone()).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{args}: {mcp}");
            assert_same_refusal(
                &format!("ax_answer {args}"),
                (status, &mcp),
                (rest_status, &body),
                "unauthorised",
            );
        }
        // A read action is unchanged.
        let (status, mcp) = mcp_call(&app, secret, "ax_answer", json!({"action": "jobs"})).await;
        assert_eq!(status, StatusCode::OK, "{mcp}");
        assert_ne!(mcp["result"]["isError"], json!(true), "{mcp}");
        let (status, _, body) =
            post_tool(&app, "ax_answer", secret, &[], json!({"action": "jobs"})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    // The admin grant reaches `backend` (the local model: no vendor CLI
    // runs, and the choice is written in this process's isolated home).
    let choose = json!({"action": "backend", "backend": "local"});
    let (status, mcp) = mcp_call(&app, ADMIN_KEY, "ax_answer", choose.clone()).await;
    assert_eq!(status, StatusCode::OK, "{mcp}");
    assert_ne!(mcp["result"]["isError"], json!(true), "{mcp}");
    assert!(
        reply_text(&mcp["result"]).contains("Answers now come from"),
        "{mcp}"
    );
    let (status, _, body) = post_tool(&app, "ax_answer", ADMIN_KEY, &[], choose).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(rest_text(&body).contains("Answers now come from"), "{body}");
    // And `test`: without a backend the tool itself answers that one is
    // required, so the call passed the gate and no vendor CLI runs.
    let probe = json!({"action": "test"});
    let (status, mcp) = mcp_call(&app, ADMIN_KEY, "ax_answer", probe.clone()).await;
    assert_eq!(status, StatusCode::OK, "{mcp}");
    assert!(mcp["result"].is_object(), "the tool answered: {mcp}");
    assert_eq!(mcp["result"]["isError"], json!(true), "{mcp}");
    let (status, _, body) = post_tool(&app, "ax_answer", ADMIN_KEY, &[], probe).await;
    assert_ne!(status, StatusCode::FORBIDDEN, "{body}");
    assert_ne!(code(&body), "unauthorised", "{body}");
}

/// A client token without the scope a call needs: `Insufficient client
/// scope` on both transports.
#[tokio::test]
async fn a_client_scope_refusal_is_the_same_over_mcp_and_rest() {
    use ax_global_db::access;
    let (_dir, app) = fixture().await;
    let db = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let _ = access::create_member(&db, "ann", "Ann Rest", None, access::MemberRole::Admin).await;
    let (status, added) = mcp_call(
        &app,
        ADMIN_KEY,
        "ax_access",
        json!({"action":"clients.add","member_id":"ann","display_name":"REST scope client","client_type":"cli","scopes":["context:read"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{added}");
    assert_ne!(added["result"]["isError"], json!(true), "{added}");
    let client = added["result"]["structuredContent"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("client id: {added}"))
        .to_owned();
    let (_, issued) = mcp_call(
        &app,
        ADMIN_KEY,
        "ax_access",
        json!({"action":"tokens.issue","client_id":client}),
    )
    .await;
    let token = issued["result"]["structuredContent"]["credential"]["token"]
        .as_str()
        .unwrap_or_else(|| panic!("token: {issued}"))
        .to_owned();

    let args = json!({"body": "A client with context:read only may not write."});
    let (status, mcp) = mcp_call(&app, &token, "ax_remember", args.clone()).await;
    let (rest_status, _, body) = post_tool(&app, "ax_remember", &token, &[], args).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{mcp}");
    assert_eq!(mcp["error"], "Insufficient client scope");
    assert_same_refusal(
        "client scope",
        (status, &mcp),
        (rest_status, &body),
        "unauthorised",
    );
}

// ---------------------------------------------------------------------------
// The adapter's own answers
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_call_that_writes_needs_post() {
    let (_dir, app) = fixture().await;
    for path in [
        "/v1/projects/alpha/tools/ax_learned_memory?action=consolidate",
        "/v1/projects/alpha/tools/ax_remember?body=x",
    ] {
        let (status, headers, body) = rest(&app, "GET", path, Some(ADMIN_KEY), &[], None).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{path}: {body}");
        assert_eq!(code(&body), "invalid", "{body}");
        assert_eq!(
            headers.get("allow").and_then(|v| v.to_str().ok()),
            Some("POST"),
            "{path}"
        );
    }
}

#[test]
fn query_arguments_are_typed_by_the_tool_schema() {
    let schema = json!({
        "limit": { "type": "integer" },
        "minScore": { "type": "number" },
        "dryRun": { "type": "boolean" },
        "filter": { "type": "object" },
        "tags": { "type": "array", "items": { "type": "string" } },
        "ids": { "type": "array", "items": { "type": "integer" } },
        "query": { "type": "string" },
        "depth": { "type": ["string", "null"] }
    });
    let properties: &Map<String, Value> = schema.as_object().unwrap();
    let args = tools_rest::query_args(
        Some("limit=3&minScore=0.5&dryRun=true&filter=%7B%22a%22%3A1%7D&tags=a&tags=b%20c&ids=[1,2]&query=42&depth=hot&extra=7"),
        Some(properties),
    );
    assert_eq!(
        args,
        json!({
            "limit": 3,
            "minScore": 0.5,
            "dryRun": true,
            "filter": {"a": 1},
            "tags": ["a", "b c"],
            "ids": [1, 2],
            "query": "42",
            "depth": "hot",
            "extra": "7"
        })
    );
    // A value that is not of its type stays text: the tool rejects it as it
    // would over MCP.
    let args = tools_rest::query_args(Some("limit=many&dryRun=yes"), Some(properties));
    assert_eq!(args, json!({"limit": "many", "dryRun": "yes"}));
}

#[tokio::test]
async fn a_get_call_reaches_the_tool_with_typed_arguments() {
    let (_dir, app) = fixture().await;
    let (status, _, body) = rest(
        &app,
        "GET",
        "/v1/projects/alpha/tools/ax_search?query=remote_fixture&limit=5",
        Some(CONTEXT_KEY),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.to_string().contains("remote_fixture"), "{body}");
}

#[tokio::test]
async fn bodies_that_are_not_a_json_object_are_refused() {
    let (_dir, app) = fixture().await;
    let path = "/v1/projects/alpha/tools/ax_learned_memory";
    let (status, _, body) = rest(
        &app,
        "POST",
        path,
        Some(CONTEXT_KEY),
        &[("content-type", "text/plain")],
        Some(r#"{"action":"status"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{body}");
    assert_eq!(code(&body), "invalid");
    assert!(message(&body).contains("application/json"), "{body}");
    for text in ["[1]", "{", "\"status\""] {
        let (status, _, body) = rest(
            &app,
            "POST",
            path,
            Some(CONTEXT_KEY),
            &[("content-type", "application/json")],
            Some(text),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{text}: {body}");
        assert_eq!(code(&body), "invalid", "{text}");
    }
    // An empty body is no arguments, and needs no Content-Type.
    let (status, _, body) = rest(
        &app,
        "POST",
        "/v1/projects/alpha/tools/ax_status",
        Some(CONTEXT_KEY),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn tools_no_remote_host_serves_answer_404_unsupported_before_the_token() {
    let (_dir, app) = fixture().await;
    let local = registry::CAPABILITIES
        .iter()
        .find(|c| !c.served_remotely())
        .expect("a NotRemote tool");
    #[cfg_attr(feature = "intelligence", allow(unused_mut))]
    let mut cases = vec![
        (
            local.id.to_string(),
            "not served by a remote host".to_string(),
        ),
        ("ax_no_such_tool".to_string(), "Not an ax tool".to_string()),
        ("not-a-tool".to_string(), "Not an ax tool".to_string()),
    ];
    #[cfg(not(feature = "intelligence"))]
    cases.push((
        "ax_intelligence".to_string(),
        "not built into this host".to_string(),
    ));
    for (tool, why) in cases {
        for bearer in [None, Some(ADMIN_KEY)] {
            for method in ["GET", "POST"] {
                let (status, _, body) = rest(
                    &app,
                    method,
                    &format!("/v1/projects/alpha/tools/{tool}"),
                    bearer,
                    &[],
                    None,
                )
                .await;
                assert_eq!(status, StatusCode::NOT_FOUND, "{method} {tool}: {body}");
                assert_eq!(code(&body), "unsupported", "{tool}");
                assert!(message(&body).contains(&why), "{tool}: {body}");
            }
        }
    }
}

/// Every tool has one REST route: a tool with a dedicated route is refused
/// on the generic one, with the route it has.
#[tokio::test]
async fn a_tool_with_a_dedicated_route_is_not_served_by_the_generic_route() {
    let (_dir, app) = fixture().await;
    for cap in registry::CAPABILITIES
        .iter()
        .filter(|c| c.rest.is_some() && c.feature.is_none_or(built))
    {
        let route = cap.rest.expect("checked").path;
        let (status, _, body) = rest(
            &app,
            "POST",
            &format!("/v1/projects/alpha/tools/{}", cap.id),
            Some(ADMIN_KEY),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{}: {body}", cap.id);
        assert_eq!(code(&body), "unsupported");
        assert!(message(&body).contains(route), "{}: {body}", cap.id);
    }
    assert!(registry::get("ax_capabilities")
        .and_then(|c| c.rest)
        .is_some_and(|r| r.path == CAPABILITIES_ROUTE));
}

// ---------------------------------------------------------------------------
// Continuity
// ---------------------------------------------------------------------------

#[tokio::test]
async fn an_idempotency_key_replays_a_write_once_and_a_conflicting_key_is_invalid() {
    let (_dir, app) = fixture().await;
    let key = "rest-idem-0001";
    let args = json!({"body": "REST retries reuse the idempotency key.", "kind": "note"});
    let (status, _, first) = post_tool(
        &app,
        "ax_remember",
        WRITE_KEY,
        &[("idempotency-key", key)],
        args.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(
        first["id"],
        json!(key),
        "the key is the operation id: {first}"
    );
    assert!(first.get("replayed").is_none(), "{first}");

    let (status, _, again) = post_tool(
        &app,
        "ax_remember",
        WRITE_KEY,
        &[("idempotency-key", key)],
        args.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["id"], json!(key));
    assert_eq!(again["replayed"], json!(true), "written once: {again}");

    let (status, _, state) = post_tool(
        &app,
        "ax_remember",
        WRITE_KEY,
        &[("idempotency-key", key)],
        json!({"action": "status"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{state}");
    assert_eq!(state["status"], json!("committed"), "{state}");

    // P12-R07 F06: the same key with another request is 409 conflict, and
    // the other body is not written.
    let (status, _, body) = post_tool(
        &app,
        "ax_remember",
        WRITE_KEY,
        &[("idempotency-key", key)],
        json!({"body": "A different body under a used key.", "kind": "note"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(code(&body), "conflict", "{body}");
    let (status, _, found) = post_tool(
        &app,
        "ax_recall",
        WRITE_KEY,
        &[],
        json!({"query": "different body under a used key"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert!(
        !found
            .to_string()
            .contains("A different body under a used key"),
        "{found}"
    );
    // Another credential has keys of its own.
    let (status, _, other) = post_tool(
        &app,
        "ax_remember",
        ADMIN_KEY,
        &[("idempotency-key", "rest-idem-0005")],
        json!({"body": "The admin key's own write.", "kind": "note"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{other}");
    // A key that is not an operation id is 400 before anything runs.
    for bad in ["has space", "a/b", "k:1"] {
        let (status, _, body) = post_tool(
            &app,
            "ax_remember",
            WRITE_KEY,
            &[("idempotency-key", bad)],
            json!({"body": "never written", "kind": "note"}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
        assert_eq!(code(&body), "invalid", "{bad}");
    }

    // The header and an operationId in the body that differ: 400, nothing
    // written under either.
    let (status, _, body) = post_tool(
        &app,
        "ax_remember",
        WRITE_KEY,
        &[("idempotency-key", "rest-idem-0002")],
        json!({"body": "conflict", "operationId": "rest-idem-0003"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(code(&body), "invalid");
    for unwritten in ["rest-idem-0002", "rest-idem-0003"] {
        let (_, _, state) = post_tool(
            &app,
            "ax_remember",
            WRITE_KEY,
            &[],
            json!({"action": "status", "operationId": unwritten}),
        )
        .await;
        assert_ne!(state["status"], json!("committed"), "{unwritten}: {state}");
    }

    // A tool without an operationId takes no key for a call that is not
    // idempotent anyway.
    let (status, _, body) = post_tool(
        &app,
        "ax_learned_memory",
        ADMIN_KEY,
        &[("idempotency-key", "rest-idem-0004")],
        json!({"action": "consolidate"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(code(&body), "invalid");
}

/// A chat started over MCP continues over REST under any of the chat-id
/// names; an id this caller was not issued is invalid.
#[tokio::test]
async fn a_chat_started_over_mcp_continues_over_rest_under_its_aliases() {
    let (_dir, app) = fixture().await;
    let (status, preflight) = mcp_call(&app, CONTEXT_KEY, "ax_preflight", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{preflight}");
    let chat = preflight["result"]["structuredContent"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("missing preflight session: {preflight}"))
        .to_owned();
    for alias in [
        "session",
        "sessionId",
        "conversation",
        "conversationId",
        "chatId",
    ] {
        let (status, _, body) = post_tool(
            &app,
            "ax_preflight",
            CONTEXT_KEY,
            &[],
            json!({ alias: chat }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{alias}: {body}");
        assert_eq!(body["session"]["id"], json!(chat), "{alias}: {body}");
    }
    let (status, _, body) = post_tool(
        &app,
        "ax_session",
        CONTEXT_KEY,
        &[],
        json!({"sessionId": chat, "action": "get"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, _, body) = post_tool(
        &app,
        "ax_preflight",
        CONTEXT_KEY,
        &[],
        json!({"chatId": "unknown-chat-1"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(code(&body), "invalid");
    // Another principal does not get the chat.
    let (status, _, body) = post_tool(
        &app,
        "ax_preflight",
        WRITE_KEY,
        &[],
        json!({"session": chat}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(code(&body), "invalid");
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_capabilities_route_carries_the_callers_grants() {
    let (_dir, app) = fixture().await;
    for (secret, write, admin) in [
        (CONTEXT_KEY, false, false),
        (WRITE_KEY, true, false),
        (ADMIN_KEY, true, true),
    ] {
        let (status, _, body) = rest(
            &app,
            "GET",
            "/v1/projects/alpha/capabilities",
            Some(secret),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["surface"], json!("remote"), "{body}");
        let caller = &body["caller"];
        assert_eq!(caller["transport"], json!("remote"), "{caller}");
        assert_eq!(caller["credential"], json!("api_key"), "{caller}");
        assert_eq!(caller["project"], json!("alpha"), "{caller}");
        assert_eq!(caller["grants"]["read"], json!(true), "{caller}");
        assert_eq!(caller["grants"]["write"], json!(write), "{caller}");
        assert_eq!(caller["grants"]["admin"], json!(admin), "{caller}");
        let listed = body["capabilities"].as_array().expect("capabilities").len();
        assert_eq!(listed, registry::CAPABILITIES.len());
    }
    // Discovery is read-only: no POST route.
    let (status, _, _) = rest(
        &app,
        "POST",
        "/v1/projects/alpha/capabilities",
        Some(CONTEXT_KEY),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn the_openapi_document_lists_exactly_the_tools_this_build_serves() {
    let (_dir, app) = fixture().await;
    let (status, _, document) = rest(&app, "GET", OPENAPI_ROUTE, None, &[], None).await;
    assert_eq!(status, StatusCode::OK, "no token is needed");
    assert_eq!(&document, tools_rest::openapi());
    let paths = document["paths"].as_object().expect("paths");

    let served: Vec<&registry::Capability> = registry::CAPABILITIES
        .iter()
        .filter(|c| c.served_remotely() && c.feature.is_none_or(built))
        .collect();
    let mut expected: BTreeSet<String> = served
        .iter()
        .map(|c| c.rest_route().expect("a served tool has a route"))
        .collect();
    expected.insert(OPENAPI_ROUTE.to_string());
    if cfg!(feature = "intelligence") {
        expected.insert("/v1/openapi/intelligence.json".to_string());
    }
    let listed: BTreeSet<String> = paths.keys().cloned().collect();
    assert_eq!(listed, expected);

    // Each generic path names its own tool, and no unbuilt or local tool
    // has a path.
    for cap in &served {
        let route = cap.rest_route().unwrap();
        if cap.rest.is_some() {
            continue;
        }
        for (method, operation) in paths[&route].as_object().expect("path item") {
            assert_eq!(
                operation["x-ax-capability"],
                json!(cap.id),
                "{method} {route}"
            );
        }
    }
    for cap in registry::CAPABILITIES
        .iter()
        .filter(|c| !c.served_remotely() || !c.feature.is_none_or(built))
    {
        let generic = registry::GENERIC_TOOL_ROUTE.replace("{tool}", cap.id);
        assert!(!paths.contains_key(&generic), "{}", cap.id);
    }
    let served_ids: BTreeSet<&str> = served.iter().map(|c| c.id).collect();
    let adapter_ids: BTreeSet<&str> = tools_rest::served_capabilities().map(|c| c.id).collect();
    assert_eq!(served_ids, adapter_ids);
}

/// A deferred or unsupported operation is 501 `unsupported` for every
/// caller, before any grant check (P12-R07 F04, SV-F04): a context key gets
/// the same answer as the admin key, over REST and MCP alike.
#[tokio::test]
async fn a_deferred_learned_memory_action_is_501_unsupported_over_rest() {
    let (_dir, app) = fixture().await;
    let operations: Vec<(&str, &str, String)> = registry::DEFERRED_OPERATIONS
        .iter()
        .map(|d| (d.capability, d.action, d.message()))
        .chain(
            registry::UNSUPPORTED_OPERATIONS
                .iter()
                .map(|u| (u.capability, u.action, u.message())),
        )
        .filter(|(capability, _, _)| *capability == "ax_learned_memory")
        .collect();
    assert!(operations.iter().any(|(_, action, _)| *action == "doctor"));
    for secret in [ADMIN_KEY, WRITE_KEY, CONTEXT_KEY] {
        for (tool, action, expected) in &operations {
            let (status, _, body) =
                post_tool(&app, tool, secret, &[], json!({"action": action})).await;
            assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{action}: {body}");
            assert_eq!(code(&body), "unsupported", "{body}");
            assert!(message(&body).contains(expected), "{action}: {body}");
            // It reads nothing, so `GET` gets the same answer, not 405
            // (P5 N01: an unsupported operation such as `doctor` included).
            let (status, _, body) = rest(
                &app,
                "GET",
                &format!("/v1/projects/alpha/tools/{tool}?action={action}"),
                Some(secret),
                &[],
                None,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "GET {action}: {body}");
            assert_eq!(code(&body), "unsupported", "{body}");
            assert!(message(&body).contains(expected), "GET {action}: {body}");
            // The same answer over MCP.
            let (status, mcp) = mcp_call(&app, secret, tool, json!({"action": action})).await;
            assert_eq!(status, StatusCode::OK, "{action}: {mcp}");
            assert_eq!(
                ax_mcp::tools::reply_error_code(tool, &mcp["result"]),
                Some(ax_mcp::tools::ErrorCode::Unsupported),
                "{mcp}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// P12-C01
// ---------------------------------------------------------------------------

/// F01: REST answers the full result. An MCP client in the default (lean)
/// mode reads the bodies in the reply text; REST carries that text and
/// every structured field the MCP reply has, plus the fields a lean reply
/// leaves out.
#[tokio::test]
async fn rest_answers_the_full_result_an_mcp_client_reads() {
    let (_dir, app) = fixture().await;
    let memory = "Full REST replies carry the recalled memory body.";
    let (status, _, stored) = post_tool(
        &app,
        "ax_remember",
        WRITE_KEY,
        &[],
        json!({"body": memory, "kind": "note"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stored}");
    let (status, _, listed) = post_tool(&app, "ax_skill", CONTEXT_KEY, &[], json!({})).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let skill = listed["skills"][0]["name"]
        .as_str()
        .unwrap_or_else(|| panic!("no skill listed: {listed}"))
        .to_owned();
    for (tool, args, marker) in [
        ("ax_preflight", json!({}), "<ax_chat session="),
        ("ax_skill", json!({"name": skill}), ""),
        (
            "ax_recall",
            json!({"query": "recalled memory body"}),
            memory,
        ),
        (
            "ax_explore",
            json!({"query": "remote_fixture"}),
            "remote_fixture",
        ),
        (
            "ax_context",
            json!({"task": "remote_fixture"}),
            "remote_fixture",
        ),
    ] {
        let (status, mcp) = mcp_call(&app, CONTEXT_KEY, tool, args.clone()).await;
        assert_eq!(status, StatusCode::OK, "{tool}: {mcp}");
        assert_ne!(mcp["result"]["isError"], json!(true), "{tool}: {mcp}");
        let mcp_text = reply_text(&mcp["result"]);
        let (status, _, body) = post_tool(&app, tool, CONTEXT_KEY, &[], args).await;
        assert_eq!(status, StatusCode::OK, "{tool}: {body}");
        // A large reply may be a context-cache stub on either transport;
        // `ax_expand` returns the rest. Nothing to compare then.
        if body.to_string().contains("contextCacheId") || mcp.to_string().contains("contextCacheId")
        {
            continue;
        }
        let text = rest_text(&body);
        if !marker.is_empty() {
            assert!(mcp_text.contains(marker), "{tool}: MCP {mcp_text}");
            assert!(text.contains(marker), "{tool}: REST {body}");
        }
        // Every structured field of the (lean) MCP reply is in the REST body.
        if let Some(lean) = mcp["result"]["structuredContent"].as_object() {
            for (key, value) in lean {
                if value.is_null() || matches!(key.as_str(), "text" | "contentText") {
                    continue;
                }
                assert!(body.get(key).is_some(), "{tool}: {key} missing from {body}");
            }
        }
    }
    // The skill body: left out of the lean structured reply, in REST's.
    let ax = ax_core::Ax::open(&_dir.path().join("alpha")).await.unwrap();
    let local = ax.get_policy_skill(&skill).await.unwrap().unwrap();
    let (_, _, body) = post_tool(&app, "ax_skill", CONTEXT_KEY, &[], json!({"name": skill})).await;
    assert!(
        rest_text(&body).contains(local.body.trim()) || body.to_string().contains("contextCacheId"),
        "{body}"
    );
    let (_, mcp) = mcp_call(&app, CONTEXT_KEY, "ax_skill", json!({"name": skill})).await;
    assert!(
        mcp["result"]["structuredContent"].get("body").is_none(),
        "the lean reply drops the body: {mcp}"
    );
}

/// F02: `HEAD` is `GET` without a body. A call that writes is 405, never
/// run, whatever the grant.
#[tokio::test]
async fn a_head_never_runs_a_write() {
    let (_dir, app) = fixture().await;
    for path in [
        "/v1/projects/alpha/tools/ax_sync",
        "/v1/projects/alpha/tools/ax_learned_memory?action=consolidate",
        "/v1/projects/alpha/tools/ax_remember?body=x",
    ] {
        let (status, headers, body) = rest(&app, "HEAD", path, Some(ADMIN_KEY), &[], None).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{path}");
        assert_eq!(body, Value::Null, "{path}: a HEAD answer has no body");
        assert_eq!(
            headers.get("allow").and_then(|v| v.to_str().ok()),
            Some("POST"),
            "{path}"
        );
    }
    // A read answers as GET does, without the body.
    let (status, _, body) = rest(
        &app,
        "HEAD",
        "/v1/projects/alpha/tools/ax_status",
        Some(CONTEXT_KEY),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, Value::Null);
}

/// F05: `sessionId` of `ax_tool_economics` is the session it reports on,
/// not a chat handle: it reaches the tool instead of "Unknown chat id".
#[tokio::test]
async fn a_session_id_the_tool_declares_reaches_the_tool() {
    let (_dir, app) = fixture().await;
    for tool in ["ax_tool_economics", "ax_cost"] {
        let (status, _, body) = post_tool(
            &app,
            tool,
            ADMIN_KEY,
            &[],
            json!({"sessionId": "economics-session-1"}),
        )
        .await;
        assert!(
            !message(&body).starts_with("Unknown chat id"),
            "{tool}: {body}"
        );
        assert_ne!(
            message(&body),
            "Invalid explicit chat identifier",
            "{tool}: {body}"
        );
        assert_eq!(status, StatusCode::OK, "{tool}: {body}");
    }
}

/// F13 (OD-31): a project whose transports setting forbids REST refuses
/// every REST route with 403 `prohibited`; MCP keeps working, and its
/// discovery says REST is forbidden.
#[tokio::test]
async fn the_host_enforces_a_transports_setting_that_forbids_rest() {
    let (dir, app) = fixture().await;
    std::fs::write(
        dir.path().join("alpha").join("ax.json"),
        r#"{"transports":{"rest":false}}"#,
    )
    .unwrap();
    let (status, _, body) = post_tool(&app, "ax_status", ADMIN_KEY, &[], json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(code(&body), "prohibited", "{body}");
    assert_eq!(message(&body), tools_rest::REST_FORBIDDEN);
    for path in [
        "/v1/projects/alpha/tools/ax_status",
        "/v1/projects/alpha/capabilities",
    ] {
        let (status, _, body) = rest(&app, "GET", path, Some(CONTEXT_KEY), &[], None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
        assert_eq!(code(&body), "prohibited", "{path}: {body}");
    }
    if built("intelligence") {
        let (status, _, body) = rest(
            &app,
            "GET",
            "/v1/projects/alpha/intelligence/status",
            Some(ADMIN_KEY),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(body.to_string().contains("prohibited"), "{body}");
    }
    // MCP is not REST: it still answers, and discovery agrees with the host.
    let (status, mcp) = mcp_call(&app, CONTEXT_KEY, "ax_capabilities", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{mcp}");
    assert_ne!(mcp["result"]["isError"], json!(true), "{mcp}");
    let forbidden = &mcp["result"]["structuredContent"]["transports"]["forbidden"];
    assert!(
        forbidden
            .as_array()
            .is_some_and(|list| list.contains(&json!("rest"))),
        "{forbidden}"
    );
    // Beta has no such setting: REST reaches it.
    let (status, _, body) = rest(
        &app,
        "GET",
        "/v1/projects/beta/tools/ax_status",
        Some(BETA_KEY),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

// ---------------------------------------------------------------------------
// P12-R06 F3: REST does not change the client of the shared engine
// ---------------------------------------------------------------------------

fn modern_version() -> &'static str {
    ax_mcp::protocol::supported_ids()
        .into_iter()
        .find(|id| ax_mcp::protocol::is_modern(id))
        .expect("a stateless-era version")
}

/// A stateless MCP `tools/call`, with `client` in `_meta` when given.
async fn modern_call(app: &Router, tool: &str, args: Value, client: Option<&str>) -> Value {
    let version = modern_version();
    let mut meta = json!({
        ax_mcp::protocol::META_PROTOCOL_VERSION: version,
        ax_mcp::protocol::META_CLIENT_CAPABILITIES: {},
    });
    if let Some(client) = client {
        meta[ax_mcp::protocol::META_CLIENT_INFO] = json!({"name": client, "version": "1"});
    }
    let body = json!({
        "jsonrpc": "2.0",
        "id": 9,
        "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": meta}
    });
    let (status, _, value) = rest(
        app,
        "POST",
        "/projects/alpha/mcp",
        Some(CONTEXT_KEY),
        &[
            ("content-type", "application/json"),
            ("accept", "application/json, text/event-stream"),
            ("mcp-protocol-version", version),
            ("mcp-method", "tools/call"),
            ("mcp-name", tool),
        ],
        Some(&body.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_ne!(value["result"]["isError"], json!(true), "{value}");
    value
}

#[tokio::test]
async fn a_rest_call_keeps_the_mcp_clients_reply_mode() {
    let (_dir, app) = fixture().await;
    let args = json!({"action": "status"});
    // A text-only client (its name holds "claude"): no structuredContent.
    let first = modern_call(&app, "ax_learned_memory", args.clone(), Some("claude-code")).await;
    assert!(
        first["result"].get("structuredContent").is_none(),
        "{first}"
    );

    // REST on the same principal and project, so the same engine: its own
    // client gets the structured answer.
    let (status, _, body) =
        post_tool(&app, "ax_learned_memory", CONTEXT_KEY, &[], args.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], json!(false), "{body}");

    // The MCP client sends no clientInfo now: it keeps its own mode, not the
    // REST client's.
    let after = modern_call(&app, "ax_learned_memory", args, None).await;
    assert!(
        after["result"].get("structuredContent").is_none(),
        "the REST client leaked into the MCP engine: {after}"
    );
}

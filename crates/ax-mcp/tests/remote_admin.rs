//! Admin extension of the remote MCP server (docs/specs/ax-admin/SPEC.md, E1-E7).
//! Real Ax projects behind the real HTTP router; API keys only.
mod common;

use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{ApiKey, Project, RemoteConfig},
    server::{router, RemoteState},
};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use jsonwebtoken::jwk::JwkSet;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

/// The one deadline for waiting on background work (call records written by
/// a background task, an index run that outlived its request). It is long on
/// purpose: the tests of this binary run in parallel and each indexes two
/// projects, so a loaded machine can be slow. A wait ends as soon as its
/// condition holds, so the deadline costs nothing when the machine is fast.
const WAIT_DEADLINE: Duration = Duration::from_secs(120);

const CONTEXT_KEY: &str = "context-only-key";
const WRITE_KEY: &str = "write-only-key";
const ADMIN_KEY: &str = "alpha-admin-key";
const BETA_KEY: &str = "beta-context-key";

/// The grant a test key stands for, for assertion messages: the key itself is a
/// secret and stays out of test output.
fn grant(secret: &str) -> &'static str {
    match secret {
        CONTEXT_KEY => "context key",
        WRITE_KEY => "write key",
        ADMIN_KEY => "admin key",
        BETA_KEY => "beta key",
        _ => "another key",
    }
}

const ADMIN_TOOLS: &[&str] = &[
    "ax_sync",
    "ax_index",
    "ax_policy_index",
    "ax_files",
    "ax_cost",
    "ax_tool_economics",
    "ax_budget",
    "ax_offline",
    "ax_neural_model",
    "ax_optimization_advice",
    "ax_logs",
    "ax_policy_manage",
    "ax_seeding",
    "ax_sessions",
    "ax_specs",
    "ax_settings",
    "ax_access",
    "ax_global_policy",
    "ax_api_keys",
    "ax_knowledge_export",
    "ax_delivery",
    "ax_neural_status",
    // Present in a build with the `intelligence` feature only.
    #[cfg(feature = "intelligence")]
    "ax_intelligence",
    "ax_neural_search",
    "ax_neural_rank",
    "ax_neural_predict",
    "ax_neural_explain",
    "ax_neural_model_list",
    "ax_neural_model_status",
    "ax_plugins",
    "ax_vault_folders",
    "ax_server",
    "ax_policy_review",
    "ax_policy_pack",
    "ax_policy_share",
    "ax_login",
    // Present in a build with the `orchestration` feature only.
    #[cfg(feature = "orchestration")]
    "ax_orchestration",
    // P06: consolidate and resolve are admin; a call without a read action
    // is treated as admin, so `{}` is refused like the others.
    "ax_learned_memory",
    // P13 plan decision 5: the admin log and governance view, read-only.
    "ax_admin",
];

/// The tool list a write-only credential received before the admin extension.
/// E1 compares against this recorded list, so a leak of any new tool fails.
/// Phase 2 of docs/specs/ax-admin-pillars/SPEC.md adds `ax_memory_manage`: memories
/// are project-wide already (`ax_recall`), so the spec gives listing them to the
/// context grant.
const RECORDED_WRITE_LIST: &[&str] = &[
    "ax_affected",
    // SPEC-1B of docs/specs/agent-orchestration: agents are read as skills are.
    "ax_agents",
    // The answer model's jobs (docs: guides/semantic-search#answers).
    "ax_answer",
    "ax_api",
    // Project intelligence: artifacts and intel are read with the context grant,
    // written with the memory write grant.
    "ax_artifact",
    "ax_cache_status",
    "ax_callees",
    "ax_callers",
    "ax_context",
    "ax_cycles",
    "ax_durable",
    "ax_expand",
    "ax_explore",
    // docs/specs/architecture-restore: the graph the Architecture map draws.
    "ax_graph",
    "ax_guard",
    "ax_history",
    "ax_impact",
    "ax_insights",
    "ax_intel",
    // `ax_learned_memory` is not here: P12 decision 6 lists it to a caller
    // who may read it, with its read actions only, but only while learned
    // memory is on for the project (P12-R07 F03), and it is off in these
    // fixtures.
    "ax_memory_manage",
    "ax_node",
    "ax_path",
    "ax_policy_capture",
    "ax_preflight",
    // Project memory notes: read with the context grant, written with the write grant.
    "ax_project_memory",
    "ax_recall",
    "ax_remember",
    "ax_report",
    "ax_rules",
    "ax_search",
    "ax_session",
    "ax_skill",
    "ax_stash",
    "ax_status",
];

fn isolate_usage_db() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let base = common::isolate_process();
    ONCE.call_once(|| {
        // Members, clients and tokens of these tests stay out of the real ~/.ax/global.db.
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
    });
}

fn key(id: &str, secret: &str, project: &str, write: bool, admin: bool) -> ApiKey {
    common::api_key(id, secret, project, write, admin)
}

async fn project(dir: &std::path::Path, id: &str) -> Project {
    common::indexed_project(dir, id).await
}

fn base_config(projects: Vec<Project>, api_keys: Vec<ApiKey>) -> RemoteConfig {
    common::remote_config(projects, api_keys)
}

async fn fixture() -> (tempfile::TempDir, Router) {
    fixture_with(|state| state).await
}

/// An access token from the external provider for `subject` with `scope`.
fn jwt(subject: &str, scope: &str) -> String {
    common::sign(&common::claims(subject, scope))
}

/// Two projects. alpha's subject "alpha" is an admin subject; "ann" may only
/// write. beta has no admin subject.
async fn fixture_with(
    adjust: impl FnOnce(RemoteState) -> RemoteState,
) -> (tempfile::TempDir, Router) {
    isolate_usage_db();
    let dir = tempfile::tempdir().unwrap();
    let mut alpha = project(dir.path(), "alpha").await;
    alpha.subjects.push("ann".into());
    alpha.write_subjects.push("ann".into());
    alpha.admin_subjects = vec!["alpha".into()];
    let projects = vec![alpha, project(dir.path(), "beta").await];
    let mut config = base_config(
        projects,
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
    (dir, router(adjust(RemoteState::new(config, verifier))))
}

async fn send(
    app: &Router,
    project: &str,
    secret: &str,
    session: Option<&str>,
    body: Value,
) -> (StatusCode, Option<String>, Value) {
    let (status, headers, value) = common::post(app, project, Some(secret), session, body).await;
    let session = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    (status, session, value)
}

async fn open(app: &Router, project: &str, secret: &str) -> String {
    let (status, session, _) = send(
        app,
        project,
        secret,
        None,
        common::initialize_request("admin-test"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    session.expect("session id")
}

async fn tool_names(app: &Router, project: &str, secret: &str) -> Vec<String> {
    let session = open(app, project, secret).await;
    let (status, _, body) = send(
        app,
        project,
        secret,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let mut names: Vec<String> = body["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

async fn call(
    app: &Router,
    project: &str,
    secret: &str,
    session: &str,
    name: &str,
    arguments: Value,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        project,
        secret,
        Some(session),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
    )
    .await;
    (status, body)
}

fn text(body: &Value) -> String {
    body.pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

#[tokio::test]
async fn e1_non_admin_credentials_see_the_recorded_list_and_cannot_call_admin_tools() {
    let (_dir, app) = fixture().await;
    let write_list = tool_names(&app, "alpha", WRITE_KEY).await;
    assert_eq!(write_list, RECORDED_WRITE_LIST);
    let context_list = tool_names(&app, "alpha", CONTEXT_KEY).await;
    let expected: Vec<&str> = RECORDED_WRITE_LIST
        .iter()
        .copied()
        .filter(|name| *name != "ax_remember")
        .collect();
    assert_eq!(context_list, expected);
    // P12-R07 F03: learned memory is off for alpha on this host, so a
    // caller without the admin grant is not offered `ax_learned_memory` (its
    // read actions would answer `disabled`); the lists above hold it out.
    // The read-only entry it gets while learned memory is on (read actions
    // only, read-only, no admin scope) is shaped by the `learned_reads`
    // branch of `rewrite_tool_list`; switching learned memory on needs the
    // machine configuration, which this process-wide fixture leaves alone.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        let listed = tool_names(&app, "alpha", secret).await;
        assert!(
            !listed.iter().any(|name| name == "ax_learned_memory"),
            "listed to the {} while learned memory is off",
            grant(secret)
        );
    }
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        let session = open(&app, "alpha", secret).await;
        for tool in ADMIN_TOOLS {
            let (status, body) = call(&app, "alpha", secret, &session, tool, json!({})).await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "{tool} with the {}",
                grant(secret)
            );
            assert_eq!(body["error"], "Tool is unavailable remotely", "{tool}");
        }
    }
}

/// P06-R04: a read grant reads learned memory (status, show, conflicts) but
/// cannot consolidate or resolve; the admin grant reaches consolidate, which
/// is refused with `prohibited` while learned memory is off. A remote answer
/// carries no local path.
#[tokio::test]
async fn learned_memory_reads_need_a_grant_and_consolidate_needs_admin() {
    let (_dir, app) = fixture().await;
    let session = open(&app, "alpha", CONTEXT_KEY).await;
    let (status, body) = call(
        &app,
        "alpha",
        CONTEXT_KEY,
        &session,
        "ax_learned_memory",
        json!({"action": "status"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    assert!(text(&body).contains("Learned memory is off"), "{body}");
    assert!(!body.to_string().contains("store_path"), "{body}");
    for args in [
        json!({"action": "consolidate"}),
        json!({"action": "consolidate", "dryRun": true}),
        json!({"action": "resolve", "conflictId": "c1", "resolution": "kept a"}),
    ] {
        for secret in [CONTEXT_KEY, WRITE_KEY] {
            let session = open(&app, "alpha", secret).await;
            let (status, body) = call(
                &app,
                "alpha",
                secret,
                &session,
                "ax_learned_memory",
                args.clone(),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "{args} with the {}",
                grant(secret)
            );
            assert_eq!(body["error"], "Tool is unavailable remotely", "{args}");
        }
    }
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_learned_memory",
        json!({"action": "consolidate"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        ax_mcp::tools::reply_error_code("ax_learned_memory", &body["result"]),
        Some(ax_mcp::tools::ErrorCode::Prohibited),
        "{body}"
    );
}

/// One request on the generic REST route of `ax_learned_memory`: a GET with
/// `query`, or a POST with `args` as its body.
async fn rest_learned_memory(
    app: &Router,
    secret: &str,
    query: Option<&str>,
    args: Option<Value>,
) -> (StatusCode, Value) {
    let path = "/v1/projects/alpha/tools/ax_learned_memory";
    let request = match (query, args) {
        (Some(query), _) => axum::http::Request::get(format!("{path}?{query}"))
            .header("authorization", format!("Bearer {secret}"))
            .body(axum::body::Body::empty())
            .unwrap(),
        (None, args) => axum::http::Request::post(path)
            .header("authorization", format!("Bearer {secret}"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                args.unwrap_or_else(|| json!({})).to_string(),
            ))
            .unwrap(),
    };
    let response = tower::ServiceExt::oneshot(app.clone(), request)
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// P14-R07 (plan decision 4, OD-37 answer 13): `affected` (a read) and
/// `sweep` (a write, also as a dry run) need the admin grant over remote
/// MCP and the generic REST route alike. Without it the gate refuses
/// (`unauthorised` over REST); with it the call reaches the service, which
/// answers `prohibited` while learned memory is off.
#[tokio::test]
async fn affected_needs_admin_over_mcp_and_rest() {
    let (_dir, app) = fixture().await;
    let calls = [
        json!({"action": "affected", "sourceId": "memory:m1"}),
        json!({"action": "sweep"}),
        json!({"action": "sweep", "dryRun": true}),
    ];
    for args in &calls {
        for secret in [CONTEXT_KEY, WRITE_KEY] {
            let session = open(&app, "alpha", secret).await;
            let (status, body) = call(
                &app,
                "alpha",
                secret,
                &session,
                "ax_learned_memory",
                args.clone(),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "{args} with the {}",
                grant(secret)
            );
            assert_eq!(body["error"], "Tool is unavailable remotely", "{args}");
            let (status, rest) = rest_learned_memory(&app, secret, None, Some(args.clone())).await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "REST {args} with the {}: {rest}",
                grant(secret)
            );
            assert_eq!(rest["error"]["code"], "unauthorised", "{args}: {rest}");
        }
        let session = open(&app, "alpha", ADMIN_KEY).await;
        let (status, body) = call(
            &app,
            "alpha",
            ADMIN_KEY,
            &session,
            "ax_learned_memory",
            args.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{args}: {body}");
        assert_eq!(
            ax_mcp::tools::reply_error_code("ax_learned_memory", &body["result"]),
            Some(ax_mcp::tools::ErrorCode::Prohibited),
            "{args}: {body}"
        );
        let (status, rest) = rest_learned_memory(&app, ADMIN_KEY, None, Some(args.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "REST {args}: {rest}");
        assert_eq!(rest["error"]["code"], "prohibited", "{args}: {rest}");
    }
    // `affected` reads, so the GET of the generic route offers it; the
    // grant still decides.
    let query = "action=affected&sourceId=memory:m1";
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        let (status, rest) = rest_learned_memory(&app, secret, Some(query), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{rest}");
        assert_eq!(rest["error"]["code"], "unauthorised", "{rest}");
    }
    let (status, rest) = rest_learned_memory(&app, ADMIN_KEY, Some(query), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{rest}");
    assert_eq!(rest["error"]["code"], "prohibited", "{rest}");
}

/// P08-R06/SV-F14: the training reads a read grant reaches remotely
/// (`hardware`, `train_status`, `feasibility`) answer without a local path
/// (the projects' directory, the isolated ax home) and without a trainer
/// pid, whether they succeed or are refused while learned memory is off.
#[tokio::test]
async fn remote_training_answers_carry_no_local_paths() {
    let (dir, app) = fixture().await;
    let base = common::isolate_process();
    let local_paths = [dir.path().display().to_string(), base.display().to_string()];
    for action in ["hardware", "train_status", "feasibility"] {
        let session = open(&app, "alpha", CONTEXT_KEY).await;
        let (status, body) = call(
            &app,
            "alpha",
            CONTEXT_KEY,
            &session,
            "ax_learned_memory",
            json!({"action": action}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{action}: {body}");
        let answer = body.to_string();
        for path in &local_paths {
            assert!(!answer.contains(path.as_str()), "{action}: {answer}");
        }
        for field in ["store_path", "report_path", "feasibility_path", "\"pid\""] {
            assert!(!answer.contains(field), "{action}: {answer}");
        }
    }
}

#[tokio::test]
async fn e2_admin_key_lists_and_calls_admin_tools_on_its_own_project_only() {
    let (_dir, app) = fixture().await;
    let list = tool_names(&app, "alpha", ADMIN_KEY).await;
    for tool in ADMIN_TOOLS {
        assert!(
            list.contains(&tool.to_string()),
            "{tool} missing from {list:?}"
        );
    }
    for tool in RECORDED_WRITE_LIST {
        assert!(list.contains(&tool.to_string()), "{tool} dropped");
    }
    // No tool is in both lists while learned memory is off (P12-R07 F03:
    // `ax_learned_memory` is admin-only then), and each is listed once.
    let both = RECORDED_WRITE_LIST
        .iter()
        .filter(|tool| ADMIN_TOOLS.contains(tool))
        .count();
    assert_eq!(both, 0);
    assert_eq!(
        list.len(),
        RECORDED_WRITE_LIST.len() + ADMIN_TOOLS.len() - both
    );
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (status, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_files", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    assert!(text(&body).contains("lib.rs"), "{body}");
    // The key is granted on alpha only: beta rejects it before any tool runs.
    let (status, _, _) = send(
        &app,
        "beta",
        ADMIN_KEY,
        None,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn e2_admin_tools_are_described_as_admin_scoped_without_project_arguments() {
    let (_dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (_, _, body) = send(
        &app,
        "alpha",
        ADMIN_KEY,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let tools = body["result"]["tools"].as_array().unwrap();
    for name in ADMIN_TOOLS {
        let tool = tools.iter().find(|t| t["name"] == *name).expect(name);
        assert_eq!(
            tool["securitySchemes"][0]["scopes"],
            json!(["ax:context", "ax:write", "ax:admin"]),
            "{name}"
        );
        assert!(tool
            .pointer("/inputSchema/properties/projectPath")
            .is_none());
    }
    let read_only = |name: &str| {
        tools.iter().find(|t| t["name"] == name).unwrap()["annotations"]["readOnlyHint"].clone()
    };
    assert_eq!(read_only("ax_logs"), json!(true));
    assert_eq!(read_only("ax_files"), json!(true));
    assert_eq!(read_only("ax_index"), json!(false));
    assert_eq!(read_only("ax_sync"), json!(false));
    assert_eq!(read_only("ax_settings"), json!(false));
    assert_eq!(read_only("ax_access"), json!(false));
    let destructive = |name: &str| {
        tools.iter().find(|t| t["name"] == name).unwrap()["annotations"]["destructiveHint"].clone()
    };
    // ax_remember action=purge deletes a memory for good.
    assert_eq!(destructive("ax_remember"), json!(true));
    assert_eq!(destructive("ax_logs"), json!(false));
}

#[tokio::test]
async fn e3_admin_grants_require_write_access() {
    isolate_usage_db();
    let dir = tempfile::tempdir().unwrap();
    let alpha = project(dir.path(), "alpha").await;
    let mut config = base_config(
        vec![alpha.clone()],
        vec![key("bad", "some-key", "alpha", false, true)],
    );
    assert_eq!(
        config.validate().unwrap_err(),
        "Admin API keys must also have write access"
    );
    let mut project = alpha.clone();
    project.write_subjects = vec![];
    project.admin_subjects = vec!["alpha".into()];
    let mut config = base_config(vec![project], vec![]);
    assert_eq!(
        config.validate().unwrap_err(),
        "Admin subjects must also have write access"
    );
    let mut project = alpha;
    project.admin_subjects = vec!["alpha".into()];
    base_config(vec![project], vec![]).validate().unwrap();
}

#[tokio::test]
async fn e4_configuration_without_admin_fields_loads_and_grants_nothing() {
    isolate_usage_db();
    let dir = tempfile::tempdir().unwrap();
    let alpha = project(dir.path(), "alpha").await;
    let file = dir.path().join("remote-mcp.json");
    std::fs::write(
        &file,
        json!({
            "public_url": "https://ax.example.com",
            "oauth": {"issuer": "https://issuer.example.com/", "jwks_uri": "https://issuer.example.com/jwks"},
            "projects": [{"id": "alpha", "root": alpha.root, "subjects": ["alpha"], "write_subjects": ["alpha"]}],
            "api_keys": [{"id": "old", "sha256": hex::encode(Sha256::digest(b"old-key")), "projects": ["alpha"], "write": true}],
            "allowed_origins": []
        })
        .to_string(),
    )
    .unwrap();
    let config = RemoteConfig::load(&file).unwrap();
    assert!(config.projects[0].admin_subjects.is_empty());
    assert!(!config.api_keys[0].admin);
    // Serializing an admin-free configuration stays readable by a server without the extension.
    // Only the field names are checked: the project root is a temporary path that may
    // itself contain "admin" (the Windows CI account is "runneradmin").
    let saved = serde_json::to_value(&config).unwrap();
    assert!(
        saved["projects"][0].get("admin_subjects").is_none(),
        "{saved}"
    );
    assert!(saved["api_keys"][0].get("admin").is_none(), "{saved}");
}

#[tokio::test]
async fn e5_admin_calls_cannot_select_another_project_root() {
    let (dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let beta = dir.path().join("beta");
    for tool in ["ax_index", "ax_sync", "ax_files", "ax_logs"] {
        for field in ["projectPath", "project_path"] {
            let (status, body) = call(
                &app,
                "alpha",
                ADMIN_KEY,
                &session,
                tool,
                json!({ field: beta }),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{tool}");
            assert_eq!(
                body["error"]["code"],
                json!(-32602),
                "{tool} {field}: {body}"
            );
            assert_eq!(
                body["error"]["message"],
                "Project and policy session are selected by the authenticated connection",
                "{tool} {field}"
            );
        }
    }
}

#[tokio::test]
async fn e6_sync_and_index_update_the_pinned_project() {
    let (dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let alpha = dir.path().join("alpha");
    std::fs::write(
        alpha.join("added.rs"),
        "pub fn synced_remotely() -> u32 { 2 }\n",
    )
    .unwrap();
    let (status, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_sync", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let (_, found) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_search",
        json!({"query":"synced_remotely"}),
    )
    .await;
    assert!(text(&found).contains("synced_remotely"), "{found}");

    std::fs::write(
        alpha.join("rebuilt.rs"),
        "pub fn rebuilt_remotely() -> u32 { 3 }\n",
    )
    .unwrap();
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_index",
        json!({"force":true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let (_, found) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_search",
        json!({"query":"rebuilt_remotely"}),
    )
    .await;
    assert!(text(&found).contains("rebuilt_remotely"), "{found}");
    // The other project was never touched.
    assert!(!dir.path().join("beta/added.rs").exists());
    let beta_session = open(&app, "beta", BETA_KEY).await;
    let (_, beta) = call(
        &app,
        "beta",
        BETA_KEY,
        &beta_session,
        "ax_search",
        json!({"query":"rebuilt_remotely"}),
    )
    .await;
    assert!(!text(&beta).contains("rebuilt.rs"), "{beta}");
}

#[tokio::test]
async fn e6_two_concurrent_index_requests_both_finish_with_a_consistent_index() {
    let (_dir, app) = fixture().await;
    let first = open(&app, "alpha", ADMIN_KEY).await;
    let second = open(&app, "alpha", ADMIN_KEY).await;
    let (a, b) = tokio::join!(
        call(
            &app,
            "alpha",
            ADMIN_KEY,
            &first,
            "ax_index",
            json!({"force":true})
        ),
        call(
            &app,
            "alpha",
            ADMIN_KEY,
            &second,
            "ax_index",
            json!({"force":true})
        ),
    );
    for (status, body) in [a, b] {
        assert_eq!(status, StatusCode::OK);
        assert_ne!(body["result"]["isError"], json!(true), "{body}");
    }
    let (_, found) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &first,
        "ax_search",
        json!({"query":"remote_fixture"}),
    )
    .await;
    assert!(text(&found).contains("remote_fixture"), "{found}");
}

#[tokio::test]
async fn e7_logs_are_newest_first_paged_bounded_scoped_and_without_bodies() {
    let (_dir, app) = fixture().await;
    // Calls on beta must never show up in alpha's log.
    let beta_session = open(&app, "beta", BETA_KEY).await;
    call(
        &app,
        "beta",
        BETA_KEY,
        &beta_session,
        "ax_cycles",
        json!({}),
    )
    .await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    call(&app, "alpha", ADMIN_KEY, &session, "ax_status", json!({})).await;
    call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_search",
        json!({"query":"remote_fixture"}),
    )
    .await;
    // Call records are written by a background task.
    let mut entries = Vec::new();
    let deadline = std::time::Instant::now() + WAIT_DEADLINE;
    while std::time::Instant::now() < deadline {
        let (status, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_logs", json!({})).await;
        assert_eq!(status, StatusCode::OK);
        assert_ne!(body["result"]["isError"], json!(true), "{body}");
        entries = body["result"]["structuredContent"]["entries"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let tools: Vec<_> = entries.iter().filter_map(|e| e["tool"].as_str()).collect();
        if tools.contains(&"ax_status") && tools.contains(&"ax_search") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let tools: Vec<_> = entries.iter().filter_map(|e| e["tool"].as_str()).collect();
    assert!(
        tools.contains(&"ax_status") && tools.contains(&"ax_search"),
        "{tools:?}"
    );
    assert!(!tools.contains(&"ax_cycles"), "beta call leaked: {tools:?}");
    let ids: Vec<i64> = entries.iter().map(|e| e["id"].as_i64().unwrap()).collect();
    let mut sorted = ids.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(ids, sorted, "newest first");
    for entry in &entries {
        let mut fields: Vec<_> = entry.as_object().unwrap().keys().cloned().collect();
        fields.sort();
        // Numbers only: what was called and how it went, plus the savings
        // estimate. Never an argument or answer body (`responseKeptChars` is
        // the length of the stored preview, not the preview).
        assert_eq!(
            fields,
            [
                "at",
                "counterfactualExactFiles",
                "counterfactualFiles",
                "counterfactualTokens",
                "durationMs",
                "id",
                "ok",
                "responseChars",
                "responseKeptChars",
                "responseTokens",
                "savingsEligible",
                "sessionId",
                "tokensSaved",
                "tool",
                "transport",
            ]
        );
    }
    // Every call carries the session it belongs to, and the log filters on it.
    let of_search = entries
        .iter()
        .find(|e| e["tool"] == "ax_search")
        .and_then(|e| e["sessionId"].as_str())
        .expect("the search call has a session")
        .to_string();
    let (_, scoped) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_logs",
        json!({"fromSession": of_search}),
    )
    .await;
    let scoped = scoped["result"]["structuredContent"]["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(!scoped.is_empty());
    assert!(
        scoped.iter().all(|e| e["sessionId"] == json!(of_search)),
        "{scoped:?}"
    );
    let (_, nobody) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_logs",
        json!({"fromSession": "no-such-session"}),
    )
    .await;
    assert_eq!(
        nobody["result"]["structuredContent"]["entries"],
        json!([]),
        "{nobody}"
    );
    let (_, bad) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_logs",
        json!({"fromSession": "../other"}),
    )
    .await;
    assert_eq!(bad["result"]["isError"], json!(true), "{bad}");
    // Paging: one entry, then the next older one.
    let (_, page) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_logs",
        json!({"limit":1}),
    )
    .await;
    let page = &page["result"]["structuredContent"];
    assert_eq!(page["entries"].as_array().unwrap().len(), 1);
    let newest = page["entries"][0]["id"].as_i64().unwrap();
    assert_eq!(page["nextBefore"], json!(newest));
    let (_, older) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_logs",
        json!({"limit":1,"before":newest}),
    )
    .await;
    assert!(
        older["result"]["structuredContent"]["entries"][0]["id"]
            .as_i64()
            .unwrap()
            < newest
    );
    // The limit is capped.
    let (_, capped) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_logs",
        json!({"limit":100000}),
    )
    .await;
    assert_eq!(capped["result"]["structuredContent"]["limit"], json!(500));
    let (_, found) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_logs",
        json!({"tool":"ax_search"}),
    )
    .await;
    let found = found["result"]["structuredContent"]["entries"]
        .as_array()
        .unwrap()
        .clone();
    assert!(!found.is_empty() && found.iter().all(|e| e["tool"] == "ax_search"));
}

async fn advertised_scopes(app: Router) -> Value {
    let response = app
        .oneshot(
            Request::get("/.well-known/oauth-protected-resource")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    body["scopes_supported"].clone()
}

#[tokio::test]
async fn the_admin_scope_is_advertised_only_where_a_token_can_carry_it() {
    // An external provider with an admin subject.
    let (_dir, app) = fixture().await;
    assert_eq!(
        advertised_scopes(app).await,
        json!(["ax:context", "ax:write", "ax:admin"])
    );
    // No admin subject (admin API keys need no OAuth scope): unchanged metadata.
    isolate_usage_db();
    let dir = tempfile::tempdir().unwrap();
    let alpha = project(dir.path(), "alpha").await;
    let mut config = base_config(
        vec![alpha],
        vec![key("adm", ADMIN_KEY, "alpha", true, true)],
    );
    config.validate().unwrap();
    let config = Arc::new(config);
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        JwkSet { keys: vec![] },
        reqwest::Client::new(),
    );
    let app = router(RemoteState::new(config, verifier));
    assert_eq!(
        advertised_scopes(app).await,
        json!(["ax:context", "ax:write"])
    );
}

#[tokio::test]
async fn e1_the_non_admin_tool_list_is_the_admin_list_without_the_admin_tools() {
    let (_dir, app) = fixture().await;
    let list = |secret: &'static str| {
        let app = app.clone();
        async move {
            let session = open(&app, "alpha", secret).await;
            let (_, _, body) = send(
                &app,
                "alpha",
                secret,
                Some(&session),
                json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            )
            .await;
            body["result"]["tools"].as_array().unwrap().clone()
        }
    };
    // `ax_learned_memory` is listed to the admin grant only while learned
    // memory is off (P12-R07 F03); every other entry is the same.
    let write: Vec<Value> = list(WRITE_KEY)
        .await
        .into_iter()
        .filter(|tool| tool["name"] != "ax_learned_memory")
        .collect();
    let admin: Vec<Value> = list(ADMIN_KEY)
        .await
        .into_iter()
        .filter(|tool| !ADMIN_TOOLS.contains(&tool["name"].as_str().unwrap()))
        .collect();
    // Same definitions, schemas, annotations and order: the grant only adds.
    assert_eq!(write, admin);
}

#[tokio::test]
async fn e2_an_admin_subject_needs_the_scope_and_the_grant() {
    let (_dir, app) = fixture().await;
    let all = "ax:context ax:write ax:admin";
    let admin = tool_names(&app, "alpha", &jwt("alpha", all)).await;
    for tool in ADMIN_TOOLS {
        assert!(admin.contains(&tool.to_string()), "{tool}");
    }
    let session = open(&app, "alpha", &jwt("alpha", all)).await;
    let (status, body) = call(
        &app,
        "alpha",
        &jwt("alpha", all),
        &session,
        "ax_files",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(text(&body).contains("lib.rs"), "{body}");

    // The admin subject without the scope in the token.
    let without_scope = jwt("alpha", "ax:context ax:write");
    // A write subject that is not an admin subject, with the scope.
    let not_granted = jwt("ann", all);
    for token in [&without_scope, &not_granted] {
        assert_eq!(tool_names(&app, "alpha", token).await, RECORDED_WRITE_LIST);
        let session = open(&app, "alpha", token).await;
        for tool in ADMIN_TOOLS {
            let (status, _) = call(&app, "alpha", token, &session, tool, json!({})).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{tool}");
        }
    }
    // beta has no admin subject at all.
    let beta = jwt("beta", all);
    assert_eq!(tool_names(&app, "beta", &beta).await, RECORDED_WRITE_LIST);
}

#[tokio::test]
async fn policy_reload_history_and_project_restore_are_the_policy_actions_available_remotely() {
    let (dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    for action in ["audit", "anything"] {
        let (status, body) = call(
            &app,
            "alpha",
            ADMIN_KEY,
            &session,
            "ax_policy_index",
            json!({"action": action, "id": "english-only"}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{action}");
        assert_eq!(
            body["error"],
            "Only action=index, history, restore, shared, export, adopt, resolve, trash, trash-restore, sources and source-sync are available remotely"
        );
    }
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_policy_index",
        json!({"action": 7}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    for arguments in [json!({}), json!({"action": "index"})] {
        let (status, body) = call(
            &app,
            "alpha",
            ADMIN_KEY,
            &session,
            "ax_policy_index",
            arguments,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_ne!(body["result"]["isError"], json!(true), "{body}");
    }

    // A bundled rule that was removed from the project shows in the history
    // and is written back by a restore, without a path of the server machine.
    let root = dir.path().join("alpha");
    let rule = root.join(".agents/rules/utf8-no-bom.mdc");
    let _ = std::fs::remove_file(&rule);
    ax_policy::history::note_removed(
        &ax_policy::history::project_history_path(&root),
        "rule",
        "rules/utf8-no-bom.mdc",
    )
    .unwrap();
    assert!(!rule.exists());
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_policy_index",
        json!({"action": "history"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let entries = structured(&body)["entries"].as_array().unwrap().clone();
    assert!(
        entries
            .iter()
            .any(|e| e["item_id"] == "rules/utf8-no-bom.mdc" && e["action"] == "removed"),
        "{entries:?}"
    );
    assert!(!body.to_string().contains(dir.path().to_str().unwrap()));
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_policy_index",
        json!({"action": "restore", "id": "rules/utf8-no-bom.mdc"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    assert!(rule.is_file(), "the rule is back");
    assert_eq!(structured(&body)["action"], "restored");
    assert!(structured(&body).get("path").is_none(), "{body}");
    assert!(!body.to_string().contains(dir.path().to_str().unwrap()));

    // A rule of the machine's global policy is not restored through a project
    // connection, also not when the caller sends the server's own switch.
    let home = std::path::PathBuf::from(std::env::var_os("AX_HOME_DIR").unwrap());
    let global = home.join(".ax/global_policy/rules/old-coder-mandatory.mdc");
    let _ = std::fs::remove_file(&global);
    for arguments in [
        json!({"action": "restore", "id": "old-coder-mandatory"}),
        json!({"action": "restore", "id": "rules/old-coder-mandatory.mdc", "__axProjectOnly": false}),
    ] {
        let (_, body) = call(
            &app,
            "alpha",
            ADMIN_KEY,
            &session,
            "ax_policy_index",
            arguments.clone(),
        )
        .await;
        assert!(is_error(&body), "{arguments}: {body}");
        assert!(!global.exists(), "{arguments}: a global rule was written");
    }

    // The other grants reach none of it.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        let other = open(&app, "alpha", secret).await;
        for action in ["history", "restore"] {
            let (status, _) = call(
                &app,
                "alpha",
                secret,
                &other,
                "ax_policy_index",
                json!({"action": action, "id": "rules/utf8-no-bom.mdc"}),
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{} {action}", grant(secret));
        }
    }

    // Discovery shows the same restriction.
    let (_, _, body) = send(
        &app,
        "alpha",
        ADMIN_KEY,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let tool = body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ax_policy_index")
        .unwrap()
        .clone();
    assert_eq!(
        tool["inputSchema"]["properties"]["action"]["enum"],
        json!([
            "index",
            "history",
            "restore",
            "shared",
            "export",
            "adopt",
            "resolve",
            "trash",
            "trash-restore",
            "sources",
            "source-sync"
        ])
    );
    assert!(tool["inputSchema"]["properties"].get("id").is_some());
    assert!(tool["inputSchema"]["properties"]
        .get("__axProjectOnly")
        .is_none());
}

#[tokio::test]
async fn an_index_run_finishes_after_its_request_timed_out() {
    let (dir, app) =
        fixture_with(|state| state.with_admin_limits(Duration::from_millis(1), 4)).await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    std::fs::write(
        dir.path().join("alpha/late.rs"),
        "pub fn indexed_after_timeout() -> u32 { 9 }\n",
    )
    .unwrap();
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_index",
        json!({"force":true}),
    )
    .await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(
        body["error"],
        "The operation is still running on the server"
    );
    assert_eq!(body["running"], true);
    // The run was not dropped: the rebuilt index appears, on a fresh session too.
    let other = open(&app, "alpha", CONTEXT_KEY).await;
    let mut found = String::new();
    let deadline = std::time::Instant::now() + WAIT_DEADLINE;
    while std::time::Instant::now() < deadline {
        let (status, body) = call(
            &app,
            "alpha",
            CONTEXT_KEY,
            &other,
            "ax_search",
            json!({"query":"indexed_after_timeout"}),
        )
        .await;
        // While the index still runs the project is busy; afterwards it answers.
        assert!(
            status == StatusCode::OK || status == StatusCode::SERVICE_UNAVAILABLE,
            "{status} {body}"
        );
        found = text(&body);
        if found.contains("late.rs") && found.contains("indexed_after_timeout") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(found.contains("late.rs"), "{found}");
    // The run released the project's file lock: another writer gets it at once.
    let mut other_writer = ax_core::Ax::init(&dir.path().join("alpha")).await.unwrap();
    let synced = tokio::time::timeout(
        WAIT_DEADLINE,
        other_writer.sync(ax_extraction::orchestrator::IndexOptions::default(), None),
    )
    .await
    .expect("the file lock is free");
    assert!(synced.is_ok(), "{:?}", synced.err());
}

#[tokio::test]
async fn calls_do_not_queue_behind_a_running_index() {
    let handle = Arc::new(std::sync::Mutex::new(None));
    let keep = handle.clone();
    let (_dir, app) = fixture_with(move |state| {
        *keep.lock().unwrap() = Some(state.clone());
        state
    })
    .await;
    let state: RemoteState = handle.lock().unwrap().take().unwrap();
    let session = open(&app, "alpha", CONTEXT_KEY).await;
    let beta_session = open(&app, "beta", BETA_KEY).await;

    // alpha is being re-indexed.
    let indexing = state.hold_project("alpha").await;
    let started = std::time::Instant::now();
    let (status, body) = call(&app, "alpha", CONTEXT_KEY, &session, "ax_status", json!({})).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body["error"],
        "This project is being re-indexed; try again when it is done"
    );
    assert_eq!(body["reindexing"], true);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "told quickly, not after minutes"
    );
    // Listing tools needs no index, and the other project is not affected.
    let (status, _, _) = send(
        &app,
        "alpha",
        CONTEXT_KEY,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "beta",
        BETA_KEY,
        &beta_session,
        "ax_status",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    drop(indexing);
    let (status, _) = call(&app, "alpha", CONTEXT_KEY, &session, "ax_status", json!({})).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn index_changing_calls_are_limited_and_reads_are_not() {
    let (_dir, app) =
        fixture_with(|state| state.with_admin_limits(Duration::from_secs(60), 0)).await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    for (tool, arguments) in [
        ("ax_sync", json!({})),
        ("ax_index", json!({"force":true})),
        ("ax_policy_index", json!({})),
        (
            "ax_policy_manage",
            json!({"action":"set_enabled","kind":"rule","id":"english-only","enabled":false}),
        ),
    ] {
        let (status, body) = call(&app, "alpha", ADMIN_KEY, &session, tool, arguments).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{tool}");
        assert_eq!(
            body["error"],
            "Too many index operations are running; try again later"
        );
    }
    for tool in ["ax_files", "ax_logs", "ax_status"] {
        let (status, body) = call(&app, "alpha", ADMIN_KEY, &session, tool, json!({})).await;
        assert_eq!(status, StatusCode::OK, "{tool}");
        assert_ne!(body["result"]["isError"], json!(true), "{tool}: {body}");
    }
    // Reading one policy item is not a project change.
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_policy_manage",
        json!({"action":"get","kind":"skill","id":"no-such-skill"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

// ---------------------------------------------------------------------------
// Phase 1 of docs/specs/ax-admin-pillars/SPEC.md: skill list and policy management.

fn structured(body: &Value) -> Value {
    body["result"]["structuredContent"].clone()
}

fn is_error(body: &Value) -> bool {
    body["result"]["isError"] == json!(true) || body.get("error").is_some()
}

async fn manage(app: &Router, session: &str, arguments: Value) -> (StatusCode, Value) {
    call(
        app,
        "alpha",
        ADMIN_KEY,
        session,
        "ax_policy_manage",
        arguments,
    )
    .await
}

/// Ids of the rules and skills the next preflight for `prompt` matched: the
/// delivered ones, plus those its context budget left out (the host's global
/// policy shares that budget), and the inject text.
async fn preflight_ids(app: &Router, secret: &str, prompt: &str) -> (Vec<String>, String) {
    let session = open(app, "alpha", secret).await;
    let (status, body) = call(
        app,
        "alpha",
        secret,
        &session,
        "ax_preflight",
        json!({ "prompt": prompt }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let meta = structured(&body);
    let mut ids: Vec<String> = meta["policySources"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    for omitted in meta["contextBudget"]["omitted"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        if let Some((_, id)) = omitted.as_str().and_then(|o| o.split_once(':')) {
            ids.push(id.to_owned());
        }
    }
    (ids, text(&body))
}

#[tokio::test]
async fn f1_skill_without_name_lists_every_skill_without_bodies() {
    let (_dir, app) = fixture().await;
    let session = open(&app, "alpha", CONTEXT_KEY).await;
    let (status, body) = call(&app, "alpha", CONTEXT_KEY, &session, "ax_skill", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!is_error(&body), "{body}");
    let skills = structured(&body)["skills"].as_array().cloned().unwrap();
    assert!(!skills.is_empty(), "{body}");
    for skill in &skills {
        for key in [
            "name",
            "description",
            "scope",
            "enabled",
            "alwaysApply",
            "priority",
            "tags",
            "status",
            "group",
        ] {
            assert!(skill.get(key).is_some(), "{key} missing in {skill}");
        }
        assert!(skill.get("body").is_none(), "no bodies in the list");
    }
    let first = skills[0]["name"].as_str().unwrap().to_owned();
    assert!(text(&body).contains(&first), "{body}");

    // With a name the answer is what ax_skill gave before: the skill row itself.
    let (_, named) = call(
        &app,
        "alpha",
        CONTEXT_KEY,
        &session,
        "ax_skill",
        json!({ "name": first }),
    )
    .await;
    assert!(!is_error(&named), "{named}");
    let row = structured(&named);
    assert_eq!(row["name"], json!(first));
    assert!(row.get("skills").is_none());
    let ax = ax_core::Ax::open(&_dir.path().join("alpha")).await.unwrap();
    let local = ax.get_policy_skill(&first).await.unwrap().unwrap();
    assert!(text(&named).contains(local.body.trim()), "{named}");
}

#[tokio::test]
async fn f2_saved_skill_shows_in_skill_and_preflight_until_disabled_and_deleted() {
    let (_dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let skill = json!({
        "frontmatter": {
            "name": "remote-managed-skill",
            "description": "Managed from ax-admin",
            "triggers": ["zebrafrobnicate"],
        },
        "body": "# Remote managed\n\nFirst version.",
    });
    let (status, body) = manage(
        &app,
        &session,
        json!({"action":"save","kind":"skill","item":skill}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!is_error(&body), "{body}");
    let saved = structured(&body);
    assert_eq!(saved["ok"], json!(true));
    assert_eq!(saved["kind"], "skill");
    assert_eq!(saved["id"], "remote-managed-skill");
    assert_eq!(saved["item"]["frontmatter"]["scope"], "project");

    // Edit the body: visible through ax_skill at once, for a context-only key too.
    let mut edited = skill.clone();
    edited["body"] = json!("# Remote managed\n\nSecond version.");
    let (_, body) = manage(
        &app,
        &session,
        json!({"action":"save","kind":"skill","item":edited}),
    )
    .await;
    assert!(!is_error(&body), "{body}");
    let reader = open(&app, "alpha", CONTEXT_KEY).await;
    let (_, loaded) = call(
        &app,
        "alpha",
        CONTEXT_KEY,
        &reader,
        "ax_skill",
        json!({"name":"remote-managed-skill"}),
    )
    .await;
    assert!(text(&loaded).contains("Second version."), "{loaded}");
    let (_, listed) = call(&app, "alpha", CONTEXT_KEY, &reader, "ax_skill", json!({})).await;
    assert!(structured(&listed)["skills"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["name"] == "remote-managed-skill"));
    let (_, got) = manage(
        &app,
        &session,
        json!({"action":"get","kind":"skill","id":"remote-managed-skill"}),
    )
    .await;
    assert_eq!(
        structured(&got)["item"]["body"],
        json!("# Remote managed\n\nSecond version.")
    );
    assert!(structured(&got)["item"].get("sourcePath").is_none());

    let prompt = "please zebrafrobnicate the parser";
    let (ids, _) = preflight_ids(&app, CONTEXT_KEY, prompt).await;
    assert!(ids.contains(&"remote-managed-skill".to_owned()), "{ids:?}");

    // Disabled: no longer delivered by preflight.
    let (_, body) = manage(
        &app,
        &session,
        json!({"action":"set_enabled","kind":"skill","id":"remote-managed-skill","enabled":false}),
    )
    .await;
    assert!(!is_error(&body), "{body}");
    assert_eq!(structured(&body)["item"]["frontmatter"]["enabled"], false);
    let (ids, _) = preflight_ids(&app, CONTEXT_KEY, prompt).await;
    assert!(!ids.contains(&"remote-managed-skill".to_owned()), "{ids:?}");

    // Deleted: gone from ax_skill.
    let (_, body) = manage(
        &app,
        &session,
        json!({"action":"delete","kind":"skill","id":"remote-managed-skill"}),
    )
    .await;
    assert!(!is_error(&body), "{body}");
    let (_, gone) = call(
        &app,
        "alpha",
        CONTEXT_KEY,
        &reader,
        "ax_skill",
        json!({"name":"remote-managed-skill"}),
    )
    .await;
    assert!(is_error(&gone), "{gone}");
    let (_, again) = manage(
        &app,
        &session,
        json!({"action":"delete","kind":"skill","id":"remote-managed-skill"}),
    )
    .await;
    assert!(is_error(&again), "{again}");
}

#[tokio::test]
async fn f3_saved_rule_shows_in_rules_and_matching_until_disabled_and_deleted() {
    let (_dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let rule = json!({
        "frontmatter": {
            "id": "remote-managed-rule",
            "level": "CRITICAL",
            "triggers": ["quuxinate"],
            "scope": "project",
        },
        "body": "# Remote rule\n\nQuuxinate carefully.",
    });
    let (_, body) = manage(
        &app,
        &session,
        json!({"action":"save","kind":"rule","item":rule}),
    )
    .await;
    assert!(!is_error(&body), "{body}");
    let reader = open(&app, "alpha", CONTEXT_KEY).await;
    let rule_ids = |body: &Value| -> Vec<String> {
        structured(body)["rules"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|r| r["id"].as_str().map(str::to_owned))
            .collect()
    };
    let (_, all) = call(&app, "alpha", CONTEXT_KEY, &reader, "ax_rules", json!({})).await;
    assert!(rule_ids(&all).contains(&"remote-managed-rule".to_owned()));
    let matching = json!({"prompt":"time to quuxinate the module"});
    let (_, matched) = call(
        &app,
        "alpha",
        CONTEXT_KEY,
        &reader,
        "ax_rules",
        matching.clone(),
    )
    .await;
    assert!(
        rule_ids(&matched).contains(&"remote-managed-rule".to_owned()),
        "{matched}"
    );
    // CRITICAL rules are always inside the inject, whatever the budget.
    let (ids, inject) = preflight_ids(&app, CONTEXT_KEY, "time to quuxinate the module").await;
    assert!(ids.contains(&"remote-managed-rule".to_owned()), "{ids:?}");
    assert!(inject.contains("Quuxinate carefully."), "{inject}");

    let (_, body) = manage(
        &app,
        &session,
        json!({"action":"set_enabled","kind":"rule","id":"remote-managed-rule","enabled":false}),
    )
    .await;
    assert!(!is_error(&body), "{body}");
    let (_, matched) = call(
        &app,
        "alpha",
        CONTEXT_KEY,
        &reader,
        "ax_rules",
        matching.clone(),
    )
    .await;
    assert!(
        !rule_ids(&matched).contains(&"remote-managed-rule".to_owned()),
        "{matched}"
    );
    let (ids, inject) = preflight_ids(&app, CONTEXT_KEY, "time to quuxinate the module").await;
    assert!(!ids.contains(&"remote-managed-rule".to_owned()), "{ids:?}");
    assert!(!inject.contains("Quuxinate carefully."));

    let (_, body) = manage(
        &app,
        &session,
        json!({"action":"delete","kind":"rule","id":"remote-managed-rule"}),
    )
    .await;
    assert!(!is_error(&body), "{body}");
    let (_, all) = call(&app, "alpha", CONTEXT_KEY, &reader, "ax_rules", json!({})).await;
    assert!(!rule_ids(&all).contains(&"remote-managed-rule".to_owned()));
}

#[tokio::test]
async fn f4_policy_manage_refuses_non_admins_other_scopes_roots_paths_and_bad_ids() {
    let (dir, app) = fixture().await;
    let item =
        |fm: Value| json!({"action":"save","kind":"rule","item":{"frontmatter":fm,"body":"x"}});

    // Not listed and not callable without the admin grant.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_policy_manage".to_owned()));
        let session = open(&app, "alpha", secret).await;
        for arguments in [
            json!({"action":"get","kind":"rule","id":"x"}),
            item(json!({"id":"sneaky","level":"INFO"})),
        ] {
            let (status, body) = call(
                &app,
                "alpha",
                secret,
                &session,
                "ax_policy_manage",
                arguments,
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{}", grant(secret));
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }

    let session = open(&app, "alpha", ADMIN_KEY).await;
    // A policy root: refused before the tool runs. Another scope is the
    // capability's to decide (`policy_manage_changes_other_scopes_...` below).
    for fm in [
        json!({"id":"rooted","level":"INFO","rootId":"shared"}),
        json!({"id":"rooted2","level":"INFO","root_id":"shared"}),
    ] {
        let (status, body) = manage(&app, &session, item(fm.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{fm}");
        assert_eq!(
            body["error"], "Remote policy writes must remain project-local",
            "{fm}"
        );
    }
    // projectPath, like every admin tool.
    let (_, body) = manage(
        &app,
        &session,
        json!({"action":"get","kind":"rule","id":"x","projectPath":dir.path().join("beta")}),
    )
    .await;
    assert_eq!(body["error"]["code"], json!(-32602), "{body}");
    // Ids that could leave the policy folder, or are empty or too long.
    let long = "a".repeat(129);
    for id in [
        "../escape",
        "a/b",
        "a\\b",
        "..",
        "",
        long.as_str(),
        " padded",
    ] {
        let (_, body) = manage(
            &app,
            &session,
            json!({"action":"get","kind":"rule","id":id}),
        )
        .await;
        assert!(is_error(&body), "get {id:?}: {body}");
        assert!(text(&body).contains("invalid id"), "{id:?}: {body}");
        let (_, body) = manage(&app, &session, item(json!({"id":id,"level":"INFO"}))).await;
        assert!(text(&body).contains("invalid id"), "save {id:?}: {body}");
        for action in [
            json!({"action":"delete","kind":"skill","id":id}),
            json!({"action":"set_enabled","kind":"skill","id":id,"enabled":true}),
        ] {
            let (_, body) = manage(&app, &session, action).await;
            assert!(text(&body).contains("invalid id"), "{id:?}: {body}");
        }
    }
    assert!(!dir.path().join("escape.mdc").exists());
    // A caller cannot point a rule at a file of its choosing.
    let target = dir.path().join("planted.mdc");
    let (_, body) = manage(
        &app,
        &session,
        item(json!({"id":"sourced","level":"INFO","source":target})),
    )
    .await;
    assert!(text(&body).contains("source cannot be set"), "{body}");
    assert!(!target.exists());
    // Unknown action and kind.
    for arguments in [
        json!({"action":"rename","kind":"rule","id":"x"}),
        json!({"action":"get","kind":"memory","id":"x"}),
    ] {
        let (_, body) = manage(&app, &session, arguments).await;
        assert!(is_error(&body), "{body}");
    }
    // Admin discovery: admin-scoped, not read-only, no project argument.
    let (_, _, listed) = send(
        &app,
        "alpha",
        ADMIN_KEY,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ax_policy_manage")
        .cloned()
        .expect("listed for admin");
    assert_eq!(tool["annotations"]["readOnlyHint"], json!(false));
    assert_eq!(
        tool["inputSchema"]["properties"]["action"]["enum"],
        // `import` is for kind agent only (docs/specs/agent-orchestration/SPEC-1B.md, C6).
        json!(["get", "save", "set_enabled", "delete", "import"])
    );
}

/// docs/specs/admin-context-menus/SPEC.md, part A: whoever may change the
/// global level may change a rule or skill of another scope with
/// `ax_policy_manage`. Remotely that is the admin grant, the only credential
/// offered the tool (f4 above); a call without the capability is refused in
/// `tools::tests::policy_manage_changes_other_scopes_only_with_the_grant`.
#[tokio::test]
async fn policy_manage_changes_other_scopes_for_the_global_policy_capability() {
    let (dir, app) = fixture().await;
    let db = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let session = open(&app, "alpha", ADMIN_KEY).await;
    // A private project rule lives in this fixture's own folder, so no other
    // test of this process sees it.
    let file = dir
        .path()
        .join("alpha/.ax/policy-private/rules/wide-private-rule.mdc");
    let save = |scope: Option<&str>, body: &str| {
        let mut fm = json!({"id":"wide-private-rule","level":"INFO","alwaysApply":true});
        if let Some(scope) = scope {
            fm["scope"] = json!(scope);
        }
        json!({"action":"save","kind":"rule","item":{"frontmatter":fm,"body":body}})
    };

    // A1: the admin grant holds the capability and says so.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_global_policy",
        json!({}),
    )
    .await;
    assert_eq!(
        structured(&body)["policyScopes"],
        json!(["company", "workspace", "private_user", "private_project"]),
        "{body}"
    );

    // A2: a new item goes to the scope its frontmatter names.
    let (status, body) = manage(&app, &session, save(Some("private_project"), "Say larch.")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!is_error(&body), "{body}");
    assert_eq!(
        structured(&body)["item"]["frontmatter"]["scope"],
        "private_project"
    );
    assert!(file.is_file(), "{}", file.display());
    let (_, all) = call(&app, "alpha", ADMIN_KEY, &session, "ax_rules", json!({})).await;
    let listed = structured(&all)["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "wide-private-rule")
        .cloned()
        .expect("the rule is listed");
    assert_eq!(listed["scope"], "private_project", "{listed}");

    // A3: an existing item stays in its scope and cannot be moved.
    let (_, body) = manage(&app, &session, save(None, "Say larch twice.")).await;
    assert!(!is_error(&body), "{body}");
    assert_eq!(
        structured(&body)["item"]["frontmatter"]["scope"],
        "private_project"
    );
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("Say larch twice."));
    let (_, body) = manage(&app, &session, save(Some("project"), "Moved.")).await;
    assert!(text(&body).contains("cannot be moved"), "{body}");
    let (_, body) = manage(&app, &session, save(Some("nowhere"), "x")).await;
    assert!(is_error(&body) || body["error"].is_string(), "{body}");

    // A2: switching off and deleting work in that scope too.
    let (_, body) = manage(
        &app,
        &session,
        json!({"action":"set_enabled","kind":"rule","id":"wide-private-rule","enabled":false}),
    )
    .await;
    assert!(!is_error(&body), "{body}");
    assert_eq!(structured(&body)["item"]["frontmatter"]["enabled"], false);
    let (_, body) = manage(
        &app,
        &session,
        json!({"action":"delete","kind":"rule","id":"wide-private-rule"}),
    )
    .await;
    assert!(!is_error(&body), "{body}");
    assert!(!file.exists());

    // A6: every change left one audit row, without the text of the rule.
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT event_type, details FROM security_audit_log
         WHERE subject_type = 'policy_rule' AND subject_id = 'wide-private-rule' ORDER BY id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    let events: Vec<&str> = rows.iter().map(|(event, _)| event.as_str()).collect();
    assert_eq!(
        events,
        [
            "policy_scope.rule_saved",
            "policy_scope.rule_saved",
            "policy_scope.rule_disabled",
            "policy_scope.rule_deleted"
        ]
    );
    for (_, details) in &rows {
        let details: Value = serde_json::from_str(details).unwrap();
        assert_eq!(details["scope"], "private_project");
        assert_eq!(details["tool"], "ax_policy_manage");
        assert!(details["actor"].is_string());
        assert!(!details.to_string().contains("larch"), "{details}");
    }
    // A project item leaves none (N1).
    let mut project_item = save(None, "Project text.");
    project_item["item"]["frontmatter"]["id"] = json!("wide-project-rule");
    let (_, body) = manage(&app, &session, project_item).await;
    assert_eq!(structured(&body)["item"]["frontmatter"]["scope"], "project");
    let (count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM security_audit_log WHERE subject_id = 'wide-project-rule'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(count, 0);
}

// ---------------------------------------------------------------------------
// Phase 2 of docs/specs/ax-admin-pillars/SPEC.md: persistent memory and sessions.

async fn memory(app: &Router, secret: &str, arguments: Value) -> Value {
    let session = open(app, "alpha", secret).await;
    let (status, body) = call(
        app,
        "alpha",
        secret,
        &session,
        "ax_memory_manage",
        arguments,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn remember(app: &Router, arguments: Value) -> String {
    let session = open(app, "alpha", WRITE_KEY).await;
    let (status, body) = call(app, "alpha", WRITE_KEY, &session, "ax_remember", arguments).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!is_error(&body), "{body}");
    // Distinct update times keep "newest first" exact.
    tokio::time::sleep(Duration::from_millis(5)).await;
    structured(&body)["id"].as_str().unwrap().to_owned()
}

fn ids(list: &Value) -> Vec<String> {
    structured(list)["memories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn m1_context_key_lists_pages_filters_and_opens_memories() {
    let (_dir, app) = fixture().await;
    let baseline = structured(&memory(&app, CONTEXT_KEY, json!({"action":"list"})).await)["total"]
        .as_i64()
        .unwrap();
    let decision = remember(
        &app,
        json!({"title":"Use WAL mode","body":"SQLite runs in WAL mode for the ZEBRA reader.","kind":"decision","tags":["sqlite"]}),
    )
    .await;
    let long_body = format!("{} END-OF-BODY", "word ".repeat(120));
    let note = remember(
        &app,
        json!({"title":"Long note","body":long_body,"kind":"note","tags":["Pelican"]}),
    )
    .await;

    // Listed at once, newest first, without bodies.
    let list = memory(&app, CONTEXT_KEY, json!({"action":"list"})).await;
    let data = structured(&list);
    assert_eq!(data["total"].as_i64().unwrap(), baseline + 2, "{list}");
    assert_eq!(&ids(&list)[..2], &[note.clone(), decision.clone()]);
    let first = &data["memories"][0];
    assert!(first.get("body").is_none(), "{first}");
    let summary = first["summary"].as_str().unwrap();
    assert!(summary.chars().count() <= 200 && !summary.contains('\n'));
    assert!(!summary.contains("END-OF-BODY"));
    for field in [
        "id",
        "kind",
        "title",
        "summary",
        "tags",
        "files",
        "confidence",
        "source",
        "enabled",
        "tier",
        "createdAt",
        "updatedAt",
    ] {
        assert!(first.get(field).is_some(), "{field} missing: {first}");
    }

    // Pages.
    let page = memory(
        &app,
        CONTEXT_KEY,
        json!({"action":"list","limit":1,"offset":1}),
    )
    .await;
    assert_eq!(ids(&page), vec![decision.clone()]);
    assert_eq!(structured(&page)["total"], data["total"]);

    // Filters: kind, text (case-insensitive, title/body/tags), on/off.
    let by_kind = memory(
        &app,
        CONTEXT_KEY,
        json!({"action":"list","kind":"decision"}),
    )
    .await;
    assert!(ids(&by_kind).contains(&decision) && !ids(&by_kind).contains(&note));
    let by_body = memory(&app, CONTEXT_KEY, json!({"action":"list","text":"zebra"})).await;
    assert_eq!(ids(&by_body), vec![decision.clone()]);
    let by_tag = memory(&app, CONTEXT_KEY, json!({"action":"list","text":"pelican"})).await;
    assert_eq!(ids(&by_tag), vec![note.clone()]);
    let off = memory(&app, CONTEXT_KEY, json!({"action":"list","enabled":false})).await;
    assert!(!ids(&off).contains(&decision));

    // A memory opens with its full text.
    let got = memory(&app, CONTEXT_KEY, json!({"action":"get","id":note})).await;
    assert_eq!(structured(&got)["memory"]["body"], json!(long_body));
    assert_eq!(structured(&got)["memory"]["id"], json!(note));

    // The context key sees the tool with its read actions only.
    let session = open(&app, "alpha", CONTEXT_KEY).await;
    let (_, _, listed) = send(
        &app,
        "alpha",
        CONTEXT_KEY,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ax_memory_manage")
        .cloned()
        .expect("listed for a context key");
    assert_eq!(
        tool["inputSchema"]["properties"]["action"]["enum"],
        // cleanup only suggests: it deletes nothing.
        json!(["list", "get", "cleanup"])
    );
    assert_eq!(tool["annotations"]["readOnlyHint"], json!(true));

    // Ids and filters are checked.
    for arguments in [
        json!({"action":"get","id":"../etc/passwd"}),
        json!({"action":"get","id":"a/b"}),
        json!({"action":"list","fromSession":"../x"}),
        json!({"action":"list","enabled":"yes"}),
        json!({"action":"get","id":"no-such-memory"}),
    ] {
        let body = memory(&app, CONTEXT_KEY, arguments.clone()).await;
        assert!(is_error(&body), "{arguments}: {body}");
    }
}

async fn recall_text(app: &Router, query: &str) -> String {
    let session = open(app, "alpha", WRITE_KEY).await;
    let (status, body) = call(
        app,
        "alpha",
        WRITE_KEY,
        &session,
        "ax_recall",
        json!({"query":query}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    text(&body)
}

#[tokio::test]
async fn m2_write_key_edits_switches_off_and_forgets_and_recall_follows() {
    let (_dir, app) = fixture().await;
    let id = remember(
        &app,
        json!({"title":"Cache policy","body":"Responses are cached for an hour.","kind":"note"}),
    )
    .await;

    // Recall is project-wide, also for a chat that did not store the memory.
    let before = recall_text(&app, "cache policy").await;
    assert!(before.contains("Cache policy"), "{before}");
    // Without write the tool refuses every change and nothing changes.
    for arguments in [
        json!({"action":"update","id":id,"title":"Hijacked"}),
        json!({"action":"set_enabled","id":id,"enabled":false}),
        json!({"action":"forget","id":id}),
    ] {
        let body = memory(&app, CONTEXT_KEY, arguments.clone()).await;
        assert!(is_error(&body), "{arguments}: {body}");
        assert!(text(&body).contains("ax:write"), "{body}");
    }
    let still = memory(&app, CONTEXT_KEY, json!({"action":"get","id":id})).await;
    assert_eq!(structured(&still)["memory"]["title"], "Cache policy");

    // Edit: shows in get and in ax_recall.
    let updated = memory(
        &app,
        WRITE_KEY,
        json!({"action":"update","id":id,"title":"Quokka cache policy","body":"Quokka responses are cached for a day.","tags":["cache"],"kind":"decision"}),
    )
    .await;
    assert!(!is_error(&updated), "{updated}");
    let memory_row = &structured(&updated)["memory"];
    assert_eq!(memory_row["title"], "Quokka cache policy");
    assert_eq!(memory_row["kind"], "decision");
    assert_eq!(memory_row["tags"], json!(["cache"]));
    let recalled = recall_text(&app, "quokka cache").await;
    assert!(recalled.contains("Quokka cache policy"), "{recalled}");
    for bad in [
        json!({"action":"update","id":id,"kind":"not-a-kind"}),
        json!({"action":"update","id":id,"title":""}),
        json!({"action":"update","id":id}),
        json!({"action":"update","id":id,"tags":"cache"}),
    ] {
        assert!(
            is_error(&memory(&app, WRITE_KEY, bad.clone()).await),
            "{bad}"
        );
    }

    // Switch off: gone from recall, still listed as off.
    let off = memory(
        &app,
        WRITE_KEY,
        json!({"action":"set_enabled","id":id,"enabled":false}),
    )
    .await;
    assert!(!is_error(&off), "{off}");
    assert!(!recall_text(&app, "quokka cache")
        .await
        .contains("Quokka cache policy"));
    let listed = memory(&app, WRITE_KEY, json!({"action":"list","enabled":false})).await;
    assert!(ids(&listed).contains(&id));
    memory(
        &app,
        WRITE_KEY,
        json!({"action":"set_enabled","id":id,"enabled":true}),
    )
    .await;
    assert!(recall_text(&app, "quokka cache")
        .await
        .contains("Quokka cache policy"));

    // Forget: gone everywhere.
    let forgot = memory(&app, WRITE_KEY, json!({"action":"forget","id":id})).await;
    assert!(!is_error(&forgot), "{forgot}");
    assert!(is_error(
        &memory(&app, WRITE_KEY, json!({"action":"get","id":id})).await
    ));
    assert!(!recall_text(&app, "quokka cache")
        .await
        .contains("Quokka cache policy"));
    assert!(is_error(
        &memory(&app, WRITE_KEY, json!({"action":"forget","id":id})).await
    ));
}

fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// Writes notes for `chat` in the project at `root`, as `ax_session` does, and
/// sets their last update to `updated_at` (Unix seconds).
async fn session_notes(root: &std::path::Path, chat: &str, notes: Value, updated_at: i64) {
    // The server names a project by its canonical root, as `Ax::init` stores it.
    std::fs::create_dir_all(root).unwrap();
    let root = &root.canonicalize().unwrap();
    ax_usage::working_context_apply(root, chat, &notes, "fp-test")
        .await
        .unwrap();
    // A project's notes live in its own .ax/history.db.
    let pool = ax_usage::open_project_pool(root).await.unwrap();
    sqlx::query("UPDATE mcp_working_context SET updated_at = ? WHERE scope = ?")
        .bind(updated_at)
        .bind(format!("{chat}\u{1f}{}", root.display()))
        .execute(&pool)
        .await
        .unwrap();
}

async fn sessions(app: &Router, secret: &str, arguments: Value) -> (StatusCode, Value) {
    let session = open(app, "alpha", secret).await;
    call(app, "alpha", secret, &session, "ax_sessions", arguments).await
}

#[tokio::test]
async fn m3_admin_lists_this_projects_sessions_newest_first_and_opens_one() {
    let (dir, app) = fixture().await;
    let root = dir.path().join("alpha").canonicalize().unwrap();
    // Recent times: snapshots older than 30 days are evicted on the next write.
    let now = chrono_now();
    session_notes(
        &root,
        "m3-older-chat",
        json!({"action":"add","objective":"Older objective","facts":["one fact"]}),
        now - 200,
    )
    .await;
    session_notes(
        &root,
        "m3-newer-chat",
        json!({"action":"add","objective":"Newer objective","facts":["f1","f2"],"decisions":["d1"],"open_questions":["q1"],"files":["lib.rs"],"symbols":["remote_fixture"]}),
        now - 100,
    )
    .await;
    // A memory stored during the newer session: the turn hook names the session.
    let turns = root.join(".ax").join("turns");
    std::fs::create_dir_all(&turns).unwrap();
    std::fs::write(
        turns.join("current.json"),
        json!({"session_id":"m3-newer-chat","turn_id":"turn-1"}).to_string(),
    )
    .unwrap();
    let made = remember(
        &app,
        json!({"title":"Made in the newer session","body":"Session memory body."}),
    )
    .await;
    std::fs::remove_file(turns.join("current.json")).unwrap();
    // What the agent hooks recorded for that session.
    ax_usage::record_activity(
        &root,
        ax_usage::ActivityRecord {
            idempotency_key: "m3-event-1".into(),
            source: Some(ax_usage::ActivitySource::Hook),
            agent: Some("claude".into()),
            session_id: Some("m3-newer-chat".into()),
            operation: "turn.finish".into(),
            status: Some(ax_usage::ActivityStatus::Success),
            duration_ms: Some(42),
            summary: "turn finished".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let pool = ax_usage::open_pool().await.unwrap();
    sqlx::query(
        "INSERT OR REPLACE INTO agent_session_log (agent, session_id, model, source_mtime) VALUES ('claude', 'm3-newer-chat', 'test-model', 1)",
    )
    .execute(&pool)
    .await
    .unwrap();

    let (status, list) = sessions(&app, ADMIN_KEY, json!({"action":"list"})).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let data = structured(&list);
    let rows = data["sessions"].as_array().unwrap();
    // Connections that only called tools (this test's API clients, ax-admin
    // itself) are not agent sessions: no preflight, no prompt.
    let listed: Vec<&str> = rows.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(&listed[..2], &["m3-newer-chat", "m3-older-chat"], "{list}");
    let newer = &rows[0];
    assert_eq!(newer["objective"], "Newer objective");
    assert_eq!(newer["updatedAt"], json!((now - 100) * 1000));
    assert_eq!(
        newer["counts"],
        json!({"facts":2,"decisions":1,"openQuestions":1,"files":1,"symbols":1})
    );
    assert_eq!(newer["memories"], json!(1));
    assert_eq!(newer["agent"], "claude");
    assert_eq!(newer["model"], "test-model");
    assert_eq!(newer["calls"], json!(1));
    assert!(newer["lastActivityAt"].as_i64().is_some());
    assert_eq!(rows[1]["memories"], json!(0));
    assert!(rows[1].get("calls").is_none() && rows[1].get("agent").is_none());

    let page = structured(
        &sessions(
            &app,
            ADMIN_KEY,
            json!({"action":"list","limit":1,"offset":1}),
        )
        .await
        .1,
    );
    assert_eq!(page["sessions"][0]["id"], "m3-older-chat");
    assert_eq!(page["total"], data["total"]);

    let (status, got) = sessions(
        &app,
        ADMIN_KEY,
        json!({"action":"get","id":"m3-newer-chat"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{got}");
    let got = structured(&got);
    assert_eq!(got["session"]["facts"], json!(["f1", "f2"]));
    assert_eq!(got["session"]["decisions"], json!(["d1"]));
    assert_eq!(got["session"]["openQuestions"], json!(["q1"]));
    assert_eq!(got["session"]["files"], json!(["lib.rs"]));
    assert_eq!(got["session"]["symbols"], json!(["remote_fixture"]));
    assert_eq!(got["session"]["agent"], "claude");
    assert_eq!(got["memories"][0]["id"], json!(made));
    assert_eq!(got["memories"][0]["sessionId"], "m3-newer-chat");
    assert_eq!(
        got["calls"],
        json!([{"tool":"turn.finish","at":got["calls"][0]["at"],"ok":true,"durationMs":42}])
    );
    // The memory list filters by that session too.
    let by_session = memory(
        &app,
        CONTEXT_KEY,
        json!({"action":"list","fromSession":"m3-newer-chat"}),
    )
    .await;
    assert_eq!(ids(&by_session), vec![made]);

    for bad in ["../m3-newer-chat", "a/b", "has space", ""] {
        let (_, body) = sessions(&app, ADMIN_KEY, json!({"action":"get","id":bad})).await;
        assert!(is_error(&body), "{bad}: {body}");
    }
    let (_, body) = sessions(&app, ADMIN_KEY, json!({"action":"get","id":"never-seen"})).await;
    assert!(text(&body).contains("session not found"), "{body}");
}

#[tokio::test]
async fn m4_non_admins_cannot_see_sessions_and_other_projects_never_show() {
    let (dir, app) = fixture().await;
    let root = dir.path().join("alpha");
    session_notes(
        &root,
        "m4-own-chat",
        json!({"action":"add","objective":"Own work"}),
        chrono_now() - 30,
    )
    .await;
    // Same usage store, other project roots: beta next door, and a root that
    // merely ends like alpha's.
    session_notes(
        &dir.path().join("beta"),
        "m4-beta-chat",
        json!({"action":"add","objective":"Beta work"}),
        chrono_now() - 20,
    )
    .await;
    session_notes(
        &dir.path().join("x").join("alpha"),
        "m4-lookalike-chat",
        json!({"action":"add","objective":"Look-alike work"}),
        chrono_now() - 10,
    )
    .await;

    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_sessions".to_owned()));
        let (status, body) = sessions(&app, secret, json!({"action":"list"})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["error"], "Tool is unavailable remotely");
    }
    assert!(!tool_names(&app, "beta", BETA_KEY)
        .await
        .contains(&"ax_sessions".to_owned()));

    let (_, list) = sessions(&app, ADMIN_KEY, json!({"action":"list","limit":100})).await;
    let data = structured(&list);
    let listed: Vec<&str> = data["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert!(listed.contains(&"m4-own-chat"), "{list}");
    assert!(!listed.contains(&"m4-beta-chat"), "{list}");
    assert!(!listed.contains(&"m4-lookalike-chat"), "{list}");
    assert_eq!(data["total"].as_i64().unwrap(), listed.len() as i64);
    for foreign in ["m4-beta-chat", "m4-lookalike-chat"] {
        let (_, body) = sessions(&app, ADMIN_KEY, json!({"action":"get","id":foreign})).await;
        assert!(text(&body).contains("session not found"), "{body}");
    }
}

/// docs/specs/remote-admin-settings/SPEC.md, behaviors 1-4 and 9-11 over HTTP.
#[tokio::test]
async fn settings_are_read_and_changed_by_an_admin_on_its_own_project_only() {
    let (dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (status, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_settings", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let got = &body["result"]["structuredContent"];
    assert_eq!(
        got["settings"]["ship.target_branch"],
        json!("main"),
        "{body}"
    );
    // Project rows (including the two chat.emoji rows and the five neural
    // rows), the 10 rows of the optional orchestration module (only in a
    // build with it) and the 19 learned-memory and memory-provider rows (P13).
    let rows = if cfg!(feature = "orchestration") {
        54
    } else {
        44
    };
    assert_eq!(got["schema"].as_array().map(Vec::len), Some(rows), "{body}");

    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_settings",
        json!({"action":"set","values":{"ship.target_branch":"develop","reviews.commentLanguage":"nl"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    assert_eq!(
        body["result"]["structuredContent"]["changed"],
        json!(["reviews.commentLanguage", "ship.target_branch"]),
        "{body}"
    );
    let alpha = dir.path().join("alpha");
    let beta = dir.path().join("beta");
    assert!(std::fs::read_to_string(alpha.join(".ax/ship.toml"))
        .unwrap()
        .contains("target_branch = \"develop\""));
    assert!(std::fs::read_to_string(alpha.join("ax.json"))
        .unwrap()
        .contains("\"commentLanguage\": \"nl\""));
    assert!(!beta.join(".ax/ship.toml").exists());
    // beta's ax.json holds only its skills-and-rules selection, never alpha's settings.
    assert!(!std::fs::read_to_string(beta.join("ax.json"))
        .unwrap_or_default()
        .contains("commentLanguage"));

    // A wrong value is a tool error that names the key, and nothing is written.
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_settings",
        json!({"action":"set","values":{"ship.target_branch":"x","quality_gate.index_mode":"sometimes"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    assert!(
        text(&body).contains("quality_gate.index_mode must be one of"),
        "{body}"
    );
    assert!(std::fs::read_to_string(alpha.join(".ax/ship.toml"))
        .unwrap()
        .contains("target_branch = \"develop\""));

    // Without the admin grant neither action runs.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        let session = open(&app, "alpha", secret).await;
        for arguments in [
            json!({}),
            json!({"action":"set","values":{"ship.target_branch":"hacked"}}),
        ] {
            let (status, body) =
                call(&app, "alpha", secret, &session, "ax_settings", arguments).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }
    assert!(std::fs::read_to_string(alpha.join(".ax/ship.toml"))
        .unwrap()
        .contains("target_branch = \"develop\""));
    // The project is the connection's own: a path argument is refused.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_settings",
        json!({"projectPath": beta, "action":"set","values":{"ship.target_branch":"elsewhere"}}),
    )
    .await;
    assert_eq!(body["error"]["code"], json!(-32602), "{body}");
    assert!(!beta.join(".ax/ship.toml").exists());
}

/// docs/specs/remote-admin-access/SPEC.md, slice A: who may list and call `ax_access`.
#[tokio::test]
async fn access_is_managed_with_the_admin_grant_or_a_client_token_with_admin_scopes() {
    use ax_global_db::access;
    let (_dir, app) = fixture().await;
    let db = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let structured = |body: &Value| body["result"]["structuredContent"].clone();

    // Without the admin grant the tool is not offered and not callable.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_access".to_string()));
        let session = open(&app, "alpha", secret).await;
        for arguments in [
            json!({}),
            json!({"action":"members.list"}),
            json!({"action":"members.add","display_name":"Mallory","roles":["admin"]}),
        ] {
            let (status, body) =
                call(&app, "alpha", secret, &session, "ax_access", arguments).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }
    assert!(!access::list_members(&db)
        .await
        .unwrap()
        .iter()
        .any(|m| m.display_name == "Mallory"));

    // The project admin grant manages all three areas, but is no owner.
    assert!(tool_names(&app, "alpha", ADMIN_KEY)
        .await
        .contains(&"ax_access".to_string()));
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (status, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_access", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        structured(&body)["can"],
        json!({"team":true,"clients":true,"nodes":true}),
        "{body}"
    );
    assert_eq!(structured(&body)["caller"]["label"], json!("key:adm"));
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_access",
        json!({"action":"members.add","display_name":"Boss","roles":["owner"]}),
    )
    .await;
    // The admin grant has an owner's rights (owner's rule of 2026-11-29).
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert!(
        structured(&body)["members"]
            .as_array()
            .is_some_and(|all| all
                .iter()
                .any(|m| m["display_name"] == json!("Boss") && m["role"] == json!("owner"))),
        "{body}"
    );

    // The member id must be a subject of the project for its tokens to connect.
    let _ = access::create_member(&db, "ann", "Ann Admin", None, access::MemberRole::Admin).await;
    let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_access", json!({"action":"clients.add","member_id":"ann","display_name":"Ann's CLI","client_type":"cli","scopes":["context:read","admin:clients"]})).await;
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let manager = structured(&body)["id"].as_str().unwrap().to_string();
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_access",
        json!({"action":"tokens.issue","client_id":manager}),
    )
    .await;
    let manager_token = structured(&body)["credential"]["token"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(manager_token.starts_with("axc_"), "{body}");
    assert!(text(&body).contains("shown once"));
    assert!(
        !text(&body).contains(&manager_token),
        "the text part must not repeat the token"
    );

    // No later answer returns the token again.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_access",
        json!({"action":"clients.list"}),
    )
    .await;
    assert!(!body.to_string().contains(&manager_token));
    assert!(structured(&body)["credentials"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["token_prefix"] == manager_token[..12]));

    // A client token with admin:clients: offered, and limited to that area.
    assert!(tool_names(&app, "alpha", &manager_token)
        .await
        .contains(&"ax_access".to_string()));
    for admin_tool in ["ax_index", "ax_settings", "ax_logs"] {
        assert!(
            !tool_names(&app, "alpha", &manager_token)
                .await
                .contains(&admin_tool.to_string()),
            "{admin_tool}"
        );
    }
    let client_session = open(&app, "alpha", &manager_token).await;
    let (_, body) = call(
        &app,
        "alpha",
        &manager_token,
        &client_session,
        "ax_access",
        json!({}),
    )
    .await;
    assert_eq!(
        structured(&body)["can"],
        json!({"team":false,"clients":true,"nodes":false}),
        "{body}"
    );
    assert_eq!(structured(&body)["caller"]["role"], json!("admin"));
    let (status, body) = call(
        &app,
        "alpha",
        &manager_token,
        &client_session,
        "ax_access",
        json!({"action":"members.list"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["isError"], json!(true));
    assert_eq!(
        text(&body),
        "This credential may not use members.list: it needs admin:team"
    );
    let (_, body) = call(
        &app,
        "alpha",
        &manager_token,
        &client_session,
        "ax_access",
        json!({"action":"clients.list"}),
    )
    .await;
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    // It cannot cut off its own client, and it still gets no other admin tool.
    let (_, body) = call(
        &app,
        "alpha",
        &manager_token,
        &client_session,
        "ax_access",
        json!({"action":"clients.revoke","id":manager}),
    )
    .await;
    assert_eq!(
        text(&body),
        "You cannot revoke the client you are connected with"
    );
    let (status, _) = call(
        &app,
        "alpha",
        &manager_token,
        &client_session,
        "ax_settings",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A client token without an admin scope: not offered, not callable.
    let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_access", json!({"action":"clients.add","member_id":"ann","display_name":"Ann's reader","client_type":"cursor","scopes":["context:read"]})).await;
    let reader = structured(&body)["id"].as_str().unwrap().to_string();
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_access",
        json!({"action":"tokens.issue","client_id":reader}),
    )
    .await;
    let reader_token = structured(&body)["credential"]["token"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!tool_names(&app, "alpha", &reader_token)
        .await
        .contains(&"ax_access".to_string()));
    let reader_session = open(&app, "alpha", &reader_token).await;
    let (status, body) = call(
        &app,
        "alpha",
        &reader_token,
        &reader_session,
        "ax_access",
        json!({"action":"clients.list"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "Tool is unavailable remotely");

    // Revoking the manager's client stops its token at once.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_access",
        json!({"action":"clients.revoke","id":manager}),
    )
    .await;
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let (status, _) = call(
        &app,
        "alpha",
        &manager_token,
        &client_session,
        "ax_access",
        json!({"action":"clients.list"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Every change above is in the audit trail under the key that made it.
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT event_type, details FROM security_audit_log WHERE details LIKE '%key:adm%' ORDER BY rowid")
        .fetch_all(&db)
        .await
        .unwrap();
    let events: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        events,
        [
            "member.created",
            "client.created",
            "client.token_issued",
            "client.created",
            "client.token_issued",
            "client.revoked"
        ]
    );
    for secret in [&manager_token, &reader_token] {
        assert!(!format!("{rows:?}").contains(secret.as_str()));
    }
    // The project path cannot be chosen by the caller here either.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_access",
        json!({"projectPath":"/elsewhere"}),
    )
    .await;
    assert_eq!(body["error"]["code"], json!(-32602), "{body}");
}

/// Like `fixture`, but the server knows the file its configuration came from,
/// as `serve --config` does, so API keys can be saved. The admin key is
/// called `boss` here, so its audit rows stay apart from those of other tests.
async fn file_fixture() -> (tempfile::TempDir, Router, std::path::PathBuf) {
    isolate_usage_db();
    let dir = tempfile::tempdir().unwrap();
    let mut alpha = project(dir.path(), "alpha").await;
    alpha.subjects.push("ann".into());
    alpha.write_subjects.push("ann".into());
    alpha.admin_subjects = vec!["alpha".into()];
    let mut config = base_config(
        vec![alpha, project(dir.path(), "beta").await],
        vec![
            key("ctx", CONTEXT_KEY, "alpha", false, false),
            key("wr", WRITE_KEY, "alpha", true, false),
            key("boss", ADMIN_KEY, "alpha", true, true),
            key("beta", BETA_KEY, "beta", false, false),
        ],
    );
    let file = dir.path().join("remote-mcp.json");
    std::fs::write(&file, serde_json::to_string_pretty(&config).unwrap()).unwrap();
    config.validate().unwrap();
    let config = Arc::new(config);
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        common::signing().jwks.clone(),
        reqwest::Client::new(),
    )
    .with_api_key_file(file.clone());
    (dir, router(RemoteState::new(config, verifier)), file)
}

/// docs/specs/remote-admin-access/SPEC.md, slice B: API keys are managed for
/// the project of the connection and apply to the running server at once.
#[tokio::test]
async fn api_keys_are_managed_for_this_project_and_apply_without_a_restart() {
    use ax_global_db::access;
    let (_dir, app, file) = file_fixture().await;
    let structured = |body: &Value| body["result"]["structuredContent"].clone();
    let ids = |body: &Value| -> Vec<String> {
        body["result"]["structuredContent"]["keys"]
            .as_array()
            .unwrap_or_else(|| panic!("no keys in {body}"))
            .iter()
            .map(|k| k["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let on_disk =
        || -> Value { serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap() };

    // Without the admin grant the tool is not offered and not callable.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_api_keys".to_string()));
        let session = open(&app, "alpha", secret).await;
        for arguments in [
            json!({}),
            json!({"action":"create","id":"mallory","write":true,"admin":true}),
            json!({"action":"remove","id":"boss"}),
        ] {
            let (status, body) =
                call(&app, "alpha", secret, &session, "ax_api_keys", arguments).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }
    assert_eq!(on_disk()["api_keys"].as_array().unwrap().len(), 4);

    // The admin key sees alpha's keys only, and no hash.
    let tools = {
        let session = open(&app, "alpha", ADMIN_KEY).await;
        let (_, _, body) = send(
            &app,
            "alpha",
            ADMIN_KEY,
            Some(&session),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        )
        .await;
        body["result"]["tools"].as_array().unwrap().clone()
    };
    let listed = tools
        .iter()
        .find(|t| t["name"] == "ax_api_keys")
        .expect("offered to an admin");
    assert_eq!(listed["annotations"]["readOnlyHint"], json!(false));
    assert_eq!(
        listed["securitySchemes"][0]["scopes"],
        json!(["ax:context", "ax:write", "ax:admin"])
    );
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let write_session = open(&app, "alpha", WRITE_KEY).await;
    let (status, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_api_keys", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&body), ["ctx", "wr", "boss"]);
    assert_eq!(structured(&body)["writable"], json!(true));
    assert_eq!(structured(&body)["project"], json!("alpha"));
    assert!(!body.to_string().contains("sha256"));
    assert!(!body
        .to_string()
        .contains(&hex::encode(Sha256::digest(ADMIN_KEY.as_bytes()))));
    let own = structured(&body)["keys"][2].clone();
    assert_eq!(
        (own["id"].clone(), own["current"].clone()),
        (json!("boss"), json!(true))
    );

    // A new key: returned once, not in the text part, and it works on the next request.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_api_keys",
        json!({"action":"create","id":"ci","write":true}),
    )
    .await;
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let secret = structured(&body)["key"].as_str().unwrap().to_string();
    assert!(secret.starts_with("axk_"), "{body}");
    assert!(
        !text(&body).contains(&secret),
        "the text part must not repeat the key"
    );
    assert!(text(&body).contains("shown once"));
    let ci_session = open(&app, "alpha", &secret).await;
    assert!(tool_names(&app, "alpha", &secret)
        .await
        .contains(&"ax_remember".to_string()));
    assert!(!tool_names(&app, "alpha", &secret)
        .await
        .contains(&"ax_api_keys".to_string()));
    // The file holds its hash, never the key.
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains(&secret));
    assert!(saved.contains(&hex::encode(Sha256::digest(secret.as_bytes()))));
    // A key made on alpha does not open beta.
    let (status, _, _) = send(
        &app,
        "beta",
        &secret,
        None,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"admin-test","version":"1"}}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // No later answer repeats it.
    let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_api_keys", json!({})).await;
    assert_eq!(ids(&body), ["ctx", "wr", "boss", "ci"]);
    assert!(!body.to_string().contains(&secret));

    // A grant change reaches the key's open session: no restart, no reconnect.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_api_keys",
        json!({"action":"set_grants","id":"ci","write":true,"admin":true}),
    )
    .await;
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let (status, body) = call(
        &app,
        "alpha",
        &secret,
        &ci_session,
        "ax_api_keys",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(ids(&body), ["ctx", "wr", "boss", "ci"]);
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_api_keys",
        json!({"action":"set_grants","id":"ci","write":true,"admin":false}),
    )
    .await;
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let (status, _) = call(
        &app,
        "alpha",
        &secret,
        &ci_session,
        "ax_api_keys",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A removed key is refused on its next request; other sessions stay open.
    let (status, _) = call(
        &app,
        "alpha",
        WRITE_KEY,
        &write_session,
        "ax_status",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_api_keys",
        json!({"action":"remove","id":"wr"}),
    )
    .await;
    assert_eq!(ids(&body), ["ctx", "boss", "ci"]);
    let (status, _) = call(
        &app,
        "alpha",
        WRITE_KEY,
        &write_session,
        "ax_status",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, "alpha", &secret, &ci_session, "ax_status", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, "alpha", ADMIN_KEY, &session, "ax_status", json!({})).await;
    assert_eq!(status, StatusCode::OK);

    // beta's key cannot be reached from alpha, and the caller keeps its own key.
    for (arguments, expected) in [
        (
            json!({"action":"remove","id":"beta"}),
            "This key also covers other projects; change it in the server's configuration file",
        ),
        (
            json!({"action":"set_grants","id":"beta","write":true,"admin":true}),
            "This key also covers other projects; change it in the server's configuration file",
        ),
        (
            json!({"action":"remove","id":"boss"}),
            "You cannot remove the key you are connected with",
        ),
        (
            json!({"action":"set_grants","id":"boss","write":true,"admin":false}),
            "You cannot take the admin grant from the key you are connected with",
        ),
    ] {
        let (status, body) =
            call(&app, "alpha", ADMIN_KEY, &session, "ax_api_keys", arguments).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["result"]["isError"], json!(true), "{body}");
        assert_eq!(text(&body), expected);
    }
    let beta_session = open(&app, "beta", BETA_KEY).await;
    let (status, _) = call(
        &app,
        "beta",
        BETA_KEY,
        &beta_session,
        "ax_status",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // beta's key has no admin grant on beta, so it cannot manage keys there either.
    let (status, _) = call(
        &app,
        "beta",
        BETA_KEY,
        &beta_session,
        "ax_api_keys",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The project path cannot be chosen by the caller.
    for arguments in [
        json!({"projectPath":"/elsewhere"}),
        json!({"project_path":"/elsewhere"}),
    ] {
        let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_api_keys", arguments).await;
        assert_eq!(body["error"]["code"], json!(-32602), "{body}");
    }

    // A client token with admin:clients manages keys, but cannot hand out the
    // admin grant it does not hold; one without that scope gets nothing.
    let db = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let _ = access::create_member(&db, "ann", "Ann Admin", None, access::MemberRole::Admin).await;
    let mut tokens = Vec::new();
    for scopes in [
        json!(["context:read", "memory:write", "admin:clients"]),
        json!(["context:read", "admin:team"]),
    ] {
        let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_access", json!({"action":"clients.add","member_id":"ann","display_name":"Ann's tool","client_type":"cli","scopes":scopes})).await;
        assert_ne!(body["result"]["isError"], json!(true), "{body}");
        let client = structured(&body)["id"].as_str().unwrap().to_string();
        let (_, body) = call(
            &app,
            "alpha",
            ADMIN_KEY,
            &session,
            "ax_access",
            json!({"action":"tokens.issue","client_id":client}),
        )
        .await;
        tokens.push((
            client,
            structured(&body)["credential"]["token"]
                .as_str()
                .unwrap()
                .to_string(),
        ));
    }
    let (manager_client, manager) = tokens[0].clone();
    let (_, team_only) = tokens[1].clone();
    assert!(!tool_names(&app, "alpha", &team_only)
        .await
        .contains(&"ax_api_keys".to_string()));
    let team_session = open(&app, "alpha", &team_only).await;
    let (status, _) = call(
        &app,
        "alpha",
        &team_only,
        &team_session,
        "ax_api_keys",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(tool_names(&app, "alpha", &manager)
        .await
        .contains(&"ax_api_keys".to_string()));
    let manager_session = open(&app, "alpha", &manager).await;
    let (_, body) = call(
        &app,
        "alpha",
        &manager,
        &manager_session,
        "ax_api_keys",
        json!({}),
    )
    .await;
    assert_eq!(
        structured(&body)["can"],
        json!({"write":true,"admin":false}),
        "{body}"
    );
    let (_, body) = call(
        &app,
        "alpha",
        &manager,
        &manager_session,
        "ax_api_keys",
        json!({"action":"create","id":"up","write":true,"admin":true}),
    )
    .await;
    assert_eq!(
        text(&body),
        "Only a caller with the admin grant can give a key the admin grant"
    );
    let (_, body) = call(
        &app,
        "alpha",
        &manager,
        &manager_session,
        "ax_api_keys",
        json!({"action":"remove","id":"boss"}),
    )
    .await;
    assert_eq!(
        text(&body),
        "This key holds a grant you do not have yourself"
    );
    let (_, body) = call(
        &app,
        "alpha",
        &manager,
        &manager_session,
        "ax_api_keys",
        json!({"action":"create","id":"by-ann","write":true}),
    )
    .await;
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let by_ann = structured(&body)["key"].as_str().unwrap().to_string();

    // The audit trail: who did what, and never a key or a hash.
    let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as("SELECT event_type, subject_id, details, actor_client_id FROM security_audit_log WHERE subject_type = 'api_key' ORDER BY rowid")
        .fetch_all(&db)
        .await
        .unwrap();
    let trail: Vec<(&str, &str)> = rows.iter().map(|r| (r.0.as_str(), r.1.as_str())).collect();
    assert_eq!(
        trail,
        [
            ("api_key.created", "ci"),
            ("api_key.grants_changed", "ci"),
            ("api_key.grants_changed", "ci"),
            ("api_key.removed", "wr"),
            ("api_key.denied", "beta"),
            ("api_key.denied", "beta"),
            ("api_key.denied", "boss"),
            ("api_key.denied", "boss"),
            ("api_key.denied", "up"),
            ("api_key.denied", "boss"),
            ("api_key.created", "by-ann"),
        ]
    );
    for row in &rows[..8] {
        let details: Value = serde_json::from_str(&row.2).unwrap();
        assert_eq!(details["actor"], json!("key:boss"), "{row:?}");
        assert_eq!(details["via"], json!("remote-mcp"));
        assert_eq!(row.3, None);
    }
    assert_eq!(rows[10].3.as_deref(), Some(manager_client.as_str()));
    let everything = format!("{rows:?}");
    for value in [&secret, &by_ann] {
        assert!(!everything.contains(value.as_str()));
        assert!(!everything.contains(&hex::encode(Sha256::digest(value.as_bytes()))));
    }

    // What is on disk is what a restarted server would load, and nothing else moved.
    let disk = on_disk();
    assert_eq!(disk["projects"].as_array().unwrap().len(), 2);
    assert_eq!(disk["public_url"], json!("https://ax.example.com"));
    let loaded = RemoteConfig::load(&file).unwrap();
    assert_eq!(
        loaded
            .api_keys
            .iter()
            .map(|k| k.id.as_str())
            .collect::<Vec<_>>(),
        ["ctx", "boss", "beta", "ci", "by-ann"]
    );
}

/// Slice B rule 6: a server that was not started from a file lists its keys and changes none.
#[tokio::test]
async fn api_keys_cannot_be_saved_without_a_configuration_file() {
    let (_dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_api_keys", json!({})).await;
    assert_eq!(
        body["result"]["structuredContent"]["writable"],
        json!(false),
        "{body}"
    );
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_api_keys",
        json!({"action":"remove","id":"wr"}),
    )
    .await;
    assert_eq!(body["result"]["isError"], json!(true));
    assert_eq!(
        text(&body),
        "This server was not started from a configuration file, so API keys cannot be saved"
    );
    let write_session = open(&app, "alpha", WRITE_KEY).await;
    let (status, _) = call(
        &app,
        "alpha",
        WRITE_KEY,
        &write_session,
        "ax_status",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

/// docs/specs/remote-admin-access/SPEC-C.md: who may list and call
/// `ax_replication`, and that a server which cannot run the service has no such tool.
#[cfg(feature = "replication")]
#[tokio::test]
async fn replication_is_offered_only_where_it_can_run_and_only_to_the_right_credentials() {
    use ax_global_db::access;
    use ax_mcp::remote::replication::Host;
    let structured = |body: &Value| body["result"]["structuredContent"].clone();
    let has = |names: Vec<String>| names.contains(&"ax_replication".to_string());

    // Rule 8: a server that cannot run the service (the headless build) has no such tool.
    let (_plain_dir, plain) = fixture().await;
    assert!(!has(tool_names(&plain, "alpha", ADMIN_KEY).await));
    let session = open(&plain, "alpha", ADMIN_KEY).await;
    let (status, body) = call(
        &plain,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_replication",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "Tool is unavailable remotely");

    let (dir, app) = fixture_with(|state| state.with_replication(Host::new())).await;
    let settings = dir.path().join("alpha/.ax/command-center-node.json");

    // Without the admin grant: not offered, not callable.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!has(tool_names(&app, "alpha", secret).await));
        let session = open(&app, "alpha", secret).await;
        for arguments in [
            json!({}),
            json!({"action":"credential"}),
            json!({"action":"start","role":"primary"}),
        ] {
            let (status, body) =
                call(&app, "alpha", secret, &session, "ax_replication", arguments).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }

    // The admin grant: offered as an admin tool that changes things.
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (_, _, listed) = send(
        &app,
        "alpha",
        ADMIN_KEY,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ax_replication")
        .expect("offered")
        .clone();
    assert_eq!(tool["annotations"]["readOnlyHint"], json!(false));
    assert_eq!(
        tool["securitySchemes"][0]["scopes"],
        json!(["ax:context", "ax:write", "ax:admin"])
    );
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_replication",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(structured(&body)["settings"], Value::Null, "{body}");
    assert_eq!(structured(&body)["running"], json!(false));
    assert_eq!(
        structured(&body)["can"],
        json!({"credential":true,"replica":true})
    );
    assert_eq!(text(&body), "Replication is not set up for this project");
    // No path of the server machine in an answer.
    assert!(!body.to_string().contains(dir.path().to_str().unwrap()));
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_replication",
        json!({"action":"credential"}),
    )
    .await;
    assert_eq!(body["result"]["isError"], json!(true));
    assert_eq!(text(&body), "No local replication configuration");
    // Bad input reaches the checks of the setup code and saves nothing.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_replication",
        json!({"action":"start","role":"primary","port":80}),
    )
    .await;
    assert_eq!(text(&body), "Choose a service port between 1024 and 65535");
    for arguments in [
        json!({"projectPath":"/elsewhere"}),
        json!({"action":"start","role":"primary","project_path":"/elsewhere"}),
    ] {
        let (_, body) = call(
            &app,
            "alpha",
            ADMIN_KEY,
            &session,
            "ax_replication",
            arguments,
        )
        .await;
        assert_eq!(body["error"]["code"], json!(-32602), "{body}");
    }
    assert!(!settings.exists());

    // Client tokens: admin:nodes gets the tool without the credential or a
    // replica; another admin scope gets nothing.
    let db = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let _ = access::create_member(&db, "ann", "Ann Admin", None, access::MemberRole::Admin).await;
    let mut tokens = Vec::new();
    for scopes in [
        json!(["context:read", "admin:nodes"]),
        json!(["context:read", "admin:clients"]),
    ] {
        let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_access", json!({"action":"clients.add","member_id":"ann","display_name":"Ann's node tool","client_type":"cli","scopes":scopes})).await;
        assert_ne!(body["result"]["isError"], json!(true), "{body}");
        let client = structured(&body)["id"].as_str().unwrap().to_string();
        let (_, body) = call(
            &app,
            "alpha",
            ADMIN_KEY,
            &session,
            "ax_access",
            json!({"action":"tokens.issue","client_id":client}),
        )
        .await;
        tokens.push((
            client,
            structured(&body)["credential"]["token"]
                .as_str()
                .unwrap()
                .to_string(),
        ));
    }
    let (nodes_client, nodes_token) = tokens[0].clone();
    let (_, clients_token) = tokens[1].clone();
    assert!(!has(tool_names(&app, "alpha", &clients_token).await));
    let other = open(&app, "alpha", &clients_token).await;
    let (status, _) = call(
        &app,
        "alpha",
        &clients_token,
        &other,
        "ax_replication",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    assert!(has(tool_names(&app, "alpha", &nodes_token).await));
    for admin_tool in ["ax_index", "ax_settings", "ax_api_keys"] {
        assert!(
            !tool_names(&app, "alpha", &nodes_token)
                .await
                .contains(&admin_tool.to_string()),
            "{admin_tool}"
        );
    }
    let nodes_session = open(&app, "alpha", &nodes_token).await;
    let (_, body) = call(
        &app,
        "alpha",
        &nodes_token,
        &nodes_session,
        "ax_replication",
        json!({}),
    )
    .await;
    assert_eq!(
        structured(&body)["can"],
        json!({"credential":false,"replica":false}),
        "{body}"
    );
    let replica = json!({"action":"start","role":"replica","primary_url":"https://primary.example.com","token":"a-primary-credential-0123456789-abcdefghij"});
    for (arguments, expected) in [
        (
            json!({"action":"credential"}),
            "Reading the replication credential needs the admin grant",
        ),
        (
            replica,
            "Connecting this project as a replica needs the admin grant",
        ),
    ] {
        let (status, body) = call(
            &app,
            "alpha",
            &nodes_token,
            &nodes_session,
            "ax_replication",
            arguments,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["result"]["isError"], json!(true), "{body}");
        assert_eq!(text(&body), expected);
    }
    assert!(!settings.exists());

    // The refusals are in the audit trail as the client that asked, without the credential it sent.
    let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as("SELECT event_type, subject_id, details, actor_client_id FROM security_audit_log WHERE subject_type = 'replication' ORDER BY rowid")
        .fetch_all(&db)
        .await
        .unwrap();
    let mine: Vec<_> = rows
        .iter()
        .filter(|r| r.3.as_deref() == Some(nodes_client.as_str()))
        .collect();
    assert_eq!(mine.len(), 2, "{rows:?}");
    for row in &mine {
        assert_eq!(row.0, "replication.denied");
        assert_eq!(row.1, "alpha");
        let details: Value = serde_json::from_str(&row.2).unwrap();
        assert_eq!(details["via"], json!("remote-mcp"));
        assert_eq!(details["actor"], json!(format!("client:{nodes_client}")));
    }
    assert!(!format!("{rows:?}").contains("a-primary-credential"));
}

// Slice D, D4: the server reports its own address and sign-in, and no secret.
#[tokio::test]
async fn settings_report_what_the_server_says_about_itself_and_no_secret() {
    let (dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    for arguments in [
        json!({}),
        json!({"action":"set","values":{"ui.verbose_mcp":false}}),
    ] {
        let (status, body) =
            call(&app, "alpha", ADMIN_KEY, &session, "ax_settings", arguments).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let remote = &body["result"]["structuredContent"]["status"]["remote"];
        assert_eq!(remote["public_url"], json!(common::AUDIENCE), "{body}");
        assert_eq!(remote["project"], json!("alpha"));
        assert_eq!(
            remote["project_url"],
            json!(format!("{}/projects/alpha/mcp", common::AUDIENCE))
        );
        let issuer = reqwest::Url::parse(common::ISSUER).unwrap();
        assert_eq!(
            remote["sign_in"],
            json!({"built_in": false, "provider": issuer.host_str().unwrap()})
        );
        // This server was not given a replication host.
        assert_eq!(remote["replication"], json!(false));
        assert_eq!(remote.as_object().unwrap().len(), 5, "{remote}");
        // The embeddings status of the settings tool is still there.
        assert!(body["result"]["structuredContent"]["status"]["embeddings"].is_object());
        let whole = body.to_string();
        for secret in [ADMIN_KEY, WRITE_KEY, CONTEXT_KEY, BETA_KEY] {
            assert!(!whole.contains(secret));
            assert!(!whole.contains(&key("x", secret, "alpha", false, false).sha256));
        }
        assert!(!whole.contains(dir.path().to_str().unwrap()), "{whole}");
        assert!(!whole.contains("jwks"), "{whole}");
        assert!(
            !whole.contains("beta"),
            "another project is not named: {whole}"
        );
    }

    #[cfg(feature = "replication")]
    {
        use ax_mcp::remote::replication::Host;
        let (_dir, app) = fixture_with(|state| state.with_replication(Host::new())).await;
        let session = open(&app, "alpha", ADMIN_KEY).await;
        let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_settings", json!({})).await;
        assert_eq!(
            body["result"]["structuredContent"]["status"]["remote"]["replication"],
            json!(true),
            "{body}"
        );
    }
}

// Slice E, E2: knowledge export is for the admin grant, stays in the project
// folder, and never names a path of the server machine.
#[tokio::test]
async fn knowledge_export_is_for_the_admin_grant_and_names_no_server_path() {
    let (dir, app) = fixture().await;
    let root = dir.path().join("alpha");
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_knowledge_export".to_string()));
        let session = open(&app, "alpha", secret).await;
        for action in ["status", "export", "validate"] {
            let (status, body) = call(
                &app,
                "alpha",
                secret,
                &session,
                "ax_knowledge_export",
                json!({"action":action}),
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{action}");
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }
    assert!(
        !root.join(".ax/knowledge").exists(),
        "a refused export wrote nothing"
    );

    assert!(tool_names(&app, "alpha", ADMIN_KEY)
        .await
        .contains(&"ax_knowledge_export".to_string()));
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let mut answers = Vec::new();
    let ask = |arguments: Value| {
        let app = app.clone();
        let session = session.clone();
        async move {
            call(
                &app,
                "alpha",
                ADMIN_KEY,
                &session,
                "ax_knowledge_export",
                arguments,
            )
            .await
        }
    };

    // Before any export: usable, nothing there.
    let (status, body) = ask(json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let got = &body["result"]["structuredContent"];
    assert_eq!(got["enabled"], json!(true), "{body}");
    assert_eq!(got["outDir"], json!(".ax/knowledge"));
    assert_eq!(got["usable"], json!(true));
    assert_eq!(got["bundle"], json!(false));
    assert_eq!(got["written"], Value::Null);
    answers.push(body.to_string());

    // Validating before an export says what is missing, as an answer.
    let (_, body) = ask(json!({"action":"validate"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    answers.push(body.to_string());

    let (status, body) = ask(json!({"action":"export"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let got = &body["result"]["structuredContent"];
    assert_eq!(got["outDir"], json!(".ax/knowledge"));
    assert!(got["exported"].as_u64().is_some(), "{body}");
    assert!(got["byKind"].is_object());
    assert!(root.join(".ax/knowledge/index.md").is_file());
    answers.push(body.to_string());

    let (_, body) = ask(json!({"action":"status"})).await;
    let got = &body["result"]["structuredContent"];
    assert_eq!(got["bundle"], json!(true), "{body}");
    assert!(
        got["written"]
            .as_i64()
            .is_some_and(|ms| ms > 1_600_000_000_000),
        "{body}"
    );
    answers.push(body.to_string());

    let (_, body) = ask(json!({"action":"validate"})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let got = &body["result"]["structuredContent"];
    assert_eq!(got["missingIndex"], json!(false));
    assert!(got["pages"].as_u64().is_some());
    assert!(got["danglingLinks"].is_array());
    answers.push(body.to_string());

    // A call cannot name a folder or another project.
    for arguments in [
        json!({"action":"export","out":"/tmp/elsewhere"}),
        json!({"action":"export","outDir":"../beta"}),
        json!({"action":"status","limit":"x"}),
        json!({"action":"publish"}),
        json!({"action":"anything"}),
    ] {
        let (_, body) = ask(arguments.clone()).await;
        assert_eq!(
            body["result"]["isError"],
            json!(true),
            "{arguments}: {body}"
        );
        answers.push(body.to_string());
    }
    let (_, body) = ask(json!({"action":"export","projectPath":"/tmp"})).await;
    assert_eq!(body["error"]["code"], json!(-32602), "{body}");
    assert!(!dir.path().join("beta/.ax/knowledge").exists());

    // An export folder outside the project is refused before anything is written.
    std::fs::write(root.join("ax.json"), r#"{"okf":{"outDir":"../outside"}}"#).unwrap();
    let (_, body) = ask(json!({})).await;
    assert_eq!(
        body["result"]["structuredContent"]["usable"],
        json!(false),
        "{body}"
    );
    answers.push(body.to_string());
    let (_, body) = ask(json!({"action":"export"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    // The refusal is Ax's own sentence, not an error text of the export code.
    assert_eq!(
        text(&body),
        "The export folder in ax.json (okf.outDir) is not inside the project"
    );
    assert!(!dir.path().join("outside").exists());
    answers.push(body.to_string());
    // Switched off in the project: said in status, refused on export.
    std::fs::write(root.join("ax.json"), r#"{"okf":{"enabled":false}}"#).unwrap();
    let (_, body) = ask(json!({})).await;
    assert_eq!(
        body["result"]["structuredContent"]["enabled"],
        json!(false),
        "{body}"
    );
    let (_, body) = ask(json!({"action":"export"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    answers.push(body.to_string());

    let here = dir.path().to_str().unwrap();
    for answer in &answers {
        assert!(!answer.contains(here), "{answer}");
        assert!(!answer.contains(ADMIN_KEY));
    }

    // The audit trail: the export and the refusals, by who asked.
    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT event_type, subject_id, details FROM security_audit_log WHERE subject_type = 'knowledge_export' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    let events: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    // The publish test exports too, as another credential; this key exported once.
    assert_eq!(
        rows.iter()
            .filter(|r| r.0 == "knowledge.exported" && r.2.contains("key:adm"))
            .count(),
        1,
        "{events:?}"
    );
    // Other tests of this file are refused too and share the audit table, so
    // each refusal of this test is looked up by who asked and for what.
    for actor in ["key:ctx", "key:wr"] {
        for action in ["status", "export", "validate"] {
            assert!(
                rows.iter().any(|r| r.0 == "knowledge.denied"
                    && r.2.contains(&format!("\"actor\":\"{actor}\""))
                    && r.2.contains(&format!("\"action\":\"{action}\""))),
                "no refusal recorded for {actor} {action}: {rows:?}"
            );
        }
    }
    for (event, subject, details) in &rows {
        assert_eq!(subject, "alpha", "{event}");
        assert!(details.contains("\"via\":\"remote-mcp\""), "{details}");
        assert!(!details.contains(here), "{details}");
    }
    assert!(rows
        .iter()
        .any(|r| r.0 == "knowledge.exported" && r.2.contains("key:adm")));
}

// Slice E, E3: the neural status is read by the admin grant and names no path.
#[tokio::test]
async fn neural_status_is_read_by_the_admin_grant_only() {
    let (dir, app) = fixture().await;
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        let session = open(&app, "alpha", secret).await;
        let (status, body) = call(
            &app,
            "alpha",
            secret,
            &session,
            "ax_neural_status",
            json!({}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_neural_status",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let got = &body["result"]["structuredContent"];
    assert!(got["enabled"].is_boolean(), "{body}");
    assert!(got["model"].is_string(), "{body}");
    assert!(got["capabilities"].is_object(), "{body}");
    assert!(
        !body.to_string().contains(dir.path().to_str().unwrap()),
        "{body}"
    );
    // It is described as a tool that changes nothing.
    let (_, _, list) = send(
        &app,
        "alpha",
        ADMIN_KEY,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let tool = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ax_neural_status")
        .unwrap()
        .clone();
    assert_eq!(tool["annotations"]["readOnlyHint"], json!(true), "{tool}");
}

// Slices F and L: the plugins of the project are listed for the admin grant, with
// what each runs, and that grant trusts and untrusts them. Nobody else does.
#[tokio::test]
async fn plugins_are_listed_and_trusted_by_the_admin_grant_only() {
    let store_dir = tempfile::tempdir().unwrap();
    let store = store_dir.path().join("plugin-trust.json");
    let real_store = ax_plugins::trust_store_path();
    let real_before = real_store
        .as_ref()
        .and_then(|path| std::fs::read(path).ok());
    let (dir, app) = fixture_with({
        let store = store.clone();
        move |state| state.with_plugin_trust_store(store)
    })
    .await;
    let plugins = dir.path().join("alpha/.ax/plugins");
    std::fs::create_dir_all(plugins.join("proto")).unwrap();
    std::fs::write(
        plugins.join("proto/plugin.toml"),
        "name = \"proto\"\nextensions = [\".proto\", \".pb\"]\ncommand = \"/opt/tools/extract\"\nargs = [\"--mode\", \"fast\"]\n",
    )
    .unwrap();
    std::fs::create_dir_all(plugins.join("shader")).unwrap();
    std::fs::write(
        plugins.join("shader/plugin.toml"),
        "name = \"shader\"\nextensions = [\".glsl\"]\nwasm = \"build/shader.wasm\"\n",
    )
    .unwrap();
    // Not a plugin: no manifest, and a manifest that does not parse.
    std::fs::create_dir_all(plugins.join("empty")).unwrap();
    std::fs::create_dir_all(plugins.join("broken")).unwrap();
    std::fs::write(plugins.join("broken/plugin.toml"), "name = 7").unwrap();

    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_plugins".to_string()));
        let session = open(&app, "alpha", secret).await;
        for arguments in [json!({}), json!({"action":"trust","name":"proto"})] {
            let (status, body) =
                call(&app, "alpha", secret, &session, "ax_plugins", arguments).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }
    assert!(!store.exists(), "a refused call trusted nothing");

    let session = open(&app, "alpha", ADMIN_KEY).await;
    let ask = |arguments: Value| {
        let app = app.clone();
        let session = session.clone();
        async move {
            call(&app, "alpha", ADMIN_KEY, &session, "ax_plugins", arguments)
                .await
                .1
        }
    };
    let listed = |trusted: [bool; 2]| {
        json!([
            {"name": "proto", "extensions": [".proto", ".pb"], "mode": "process", "runs": "/opt/tools/extract --mode fast", "trusted": trusted[0]},
            {"name": "shader", "extensions": [".glsl"], "mode": "wasm", "runs": "build/shader.wasm", "trusted": trusted[1]},
        ])
    };
    let body = ask(json!({})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(
        body["result"]["structuredContent"],
        json!({"count": 2, "trustedCount": 0, "plugins": listed([false, false])}),
        "{body}"
    );
    assert!(
        !body.to_string().contains(dir.path().to_str().unwrap()),
        "{body}"
    );

    // Trusting one plugin lets that one run, and says so in the list.
    let body = ask(json!({"action":"trust","name":"proto"})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(
        body["result"]["structuredContent"]["plugins"],
        listed([true, false]),
        "{body}"
    );
    assert_eq!(
        body["result"]["structuredContent"]["trustedCount"],
        json!(1)
    );
    let host = ax_plugins::PluginHost::load_with_store(&dir.path().join("alpha"), &store);
    assert_eq!(
        host.manifests()
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["proto"]
    );
    // Trust is bound to the files: a changed plugin must be trusted again.
    std::fs::write(plugins.join("proto/extra.sh"), "echo changed").unwrap();
    let body = ask(json!({})).await;
    assert_eq!(
        body["result"]["structuredContent"]["plugins"],
        listed([false, false]),
        "{body}"
    );
    ask(json!({"action":"trust","name":"proto"})).await;
    ask(json!({"action":"trust","name":"shader"})).await;
    let body = ask(json!({"action":"untrust","name":"proto"})).await;
    assert_eq!(
        body["result"]["structuredContent"]["plugins"],
        listed([false, true]),
        "{body}"
    );

    for (arguments, message) in [
        (json!({"action":"trust"}), "name is required"),
        (json!({"action":"trust","name":"nobody"}), "no such plugin"),
        (json!({"action":"trust","name":"broken"}), "no such plugin"),
        (
            json!({"action":"untrust","name":"nobody"}),
            "no such plugin",
        ),
        (json!({"action":"install","name":"proto"}), "unknown action"),
        (
            json!({"action":"trust","name":"proto","path":"/tmp/x"}),
            "unknown argument",
        ),
    ] {
        let body = ask(arguments.clone()).await;
        assert_eq!(
            body["result"]["isError"],
            json!(true),
            "{arguments}: {body}"
        );
        assert!(
            text(&body).contains(message),
            "{arguments}: {}",
            text(&body)
        );
    }
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_plugins",
        json!({"projectPath":"/tmp"}),
    )
    .await;
    assert_eq!(body["error"]["code"], json!(-32602), "{body}");
    let body = ask(json!({"session": session})).await;
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_knowledge_export",
        json!({"session": session}),
    )
    .await;
    assert_ne!(body["result"]["isError"], json!(true), "{body}");

    // It is described as a tool that changes things, with its own arguments.
    let (_, _, list) = send(
        &app,
        "alpha",
        ADMIN_KEY,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let tool = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ax_plugins")
        .unwrap()
        .clone();
    assert_eq!(tool["annotations"]["readOnlyHint"], json!(false), "{tool}");
    assert_eq!(
        tool["inputSchema"]["properties"]["action"]["enum"],
        json!(["list", "trust", "untrust"])
    );

    // This computer's own trust store was never touched.
    assert_eq!(
        real_store
            .as_ref()
            .and_then(|path| std::fs::read(path).ok()),
        real_before
    );

    // The audit trail names the plugin, what it runs and who trusted it.
    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT event_type, subject_id, details FROM security_audit_log WHERE subject_type = 'plugin' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    let mine: Vec<(&str, &str)> = rows
        .iter()
        .filter(|r| r.2.contains("key:adm"))
        .map(|r| (r.0.as_str(), r.1.as_str()))
        .collect();
    assert_eq!(
        mine,
        [
            ("plugin.trusted", "proto"),
            ("plugin.trusted", "proto"),
            ("plugin.trusted", "shader"),
            ("plugin.untrusted", "proto")
        ],
        "{rows:?}"
    );
    let trusted = rows.iter().find(|r| r.0 == "plugin.trusted").unwrap();
    assert!(
        trusted.2.contains("/opt/tools/extract --mode fast"),
        "{}",
        trusted.2
    );
    assert!(rows.iter().all(|r| r.2.contains("\"via\":\"remote-mcp\"")));
    for actor in ["key:ctx", "key:wr"] {
        assert!(
            rows.iter().any(|r| r.0 == "plugin.denied"
                && r.2.contains(&format!("\"actor\":\"{actor}\""))
                && r.2.contains("\"action\":\"trust\"")),
            "no refusal recorded for {actor}: {rows:?}"
        );
    }
}

/// What a write credential finds in the archive, where folder documents live.
async fn archive_text(app: &Router, query: &str) -> String {
    let session = open(app, "alpha", WRITE_KEY).await;
    let (status, body) = call(
        app,
        "alpha",
        WRITE_KEY,
        &session,
        "ax_recall",
        json!({"query":query,"depth":"archive"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    text(&body)
}

// Slice H: an admin adds, imports, switches and removes vault folders; nobody else does.
#[tokio::test]
async fn vault_folders_are_managed_by_the_admin_grant_and_every_change_is_recorded() {
    let (dir, app) = fixture().await;
    let root = dir.path().join("alpha");
    let notes = dir.path().join("team notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(
        notes.join("launch.md"),
        "# Launch\n\nThe launch code word is tangerine-harbor.\n",
    )
    .unwrap();
    let real = notes.canonicalize().unwrap();
    let list_file = root.join(".ax/vault-folders.json");

    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_vault_folders".to_string()));
        let session = open(&app, "alpha", secret).await;
        for arguments in [
            json!({}),
            json!({"action":"add","name":"notes","path":real,"index":true}),
        ] {
            let (status, body) = call(
                &app,
                "alpha",
                secret,
                &session,
                "ax_vault_folders",
                arguments,
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }
    assert!(!list_file.exists(), "a refused call saved nothing");
    assert!(!archive_text(&app, "launch code word")
        .await
        .contains("tangerine-harbor"));

    let session = open(&app, "alpha", ADMIN_KEY).await;
    let ask = |arguments: Value| {
        let app = app.clone();
        let session = session.clone();
        async move {
            call(
                &app,
                "alpha",
                ADMIN_KEY,
                &session,
                "ax_vault_folders",
                arguments,
            )
            .await
            .1
        }
    };
    let folders = |body: &Value| body["result"]["structuredContent"]["folders"].clone();

    let body = ask(json!({})).await;
    assert_eq!(folders(&body), json!([]), "{body}");

    // What the Command Center refuses is refused here, and nothing is saved.
    std::fs::write(dir.path().join("a-file.txt"), "x").unwrap();
    for (arguments, message) in [
        (
            json!({"action":"add","name":"notes","path":"relative/notes"}),
            "the path must be absolute",
        ),
        (
            json!({"action":"add","name":"notes","path":dir.path().join("missing")}),
            "the folder does not exist",
        ),
        (
            json!({"action":"add","name":"notes","path":dir.path().join("a-file.txt")}),
            "not a folder",
        ),
        (
            json!({"action":"add","name":"bad/name","path":real}),
            "a name is 1-32 letters",
        ),
        (
            json!({"action":"add","name":"","path":real}),
            "a name is 1-32 letters",
        ),
        (json!({"action":"add","name":"notes"}), "path is required"),
        (json!({"action":"add","path":real}), "name is required"),
        (
            json!({"action":"add","name":"notes","path":real,"index":"yes"}),
            "index must be true or false",
        ),
        (json!({"action":"sync","name":"notes"}), "no such folder"),
        (json!({"action":"remove","name":"notes"}), "no such folder"),
        (json!({"action":"anything"}), "unknown action"),
    ] {
        let body = ask(arguments.clone()).await;
        assert_eq!(
            body["result"]["isError"],
            json!(true),
            "{arguments}: {body}"
        );
        assert!(
            text(&body).contains(message),
            "{arguments}: {}",
            text(&body)
        );
    }
    assert!(!list_file.exists());

    // Added without indexing: listed, nothing imported.
    let body = ask(json!({"action":"add","name":"notes","path":notes})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(
        folders(&body),
        json!([{"name":"notes","path":real,"index":false,"exists":true}]),
        "{body}"
    );
    assert_eq!(
        ax_memory::vault_folders::load(&root),
        vec![ax_memory::vault_folders::VaultFolder {
            name: "notes".into(),
            path: real.clone(),
            index: false
        }],
        "the Command Center reads the same list"
    );
    assert!(!archive_text(&app, "launch code word")
        .await
        .contains("tangerine-harbor"));
    let body = ask(json!({"action":"sync","name":"notes"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    assert_eq!(
        text(&body),
        "indexing is off for this folder; turn it on to sync it"
    );
    // The same name again, in another case, is refused.
    let body = ask(json!({"action":"add","name":"Notes","path":notes})).await;
    assert!(text(&body).contains("is used twice"), "{body}");

    // Indexing on imports the folder: recall finds its text.
    let body = ask(json!({"action":"set_index","name":"notes","index":true})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(
        body["result"]["structuredContent"]["report"]["added"],
        json!(1),
        "{body}"
    );
    assert_eq!(folders(&body)[0]["index"], json!(true));
    let found = archive_text(&app, "launch code word").await;
    assert!(found.contains("tangerine-harbor"), "{found}");

    // A changed file is picked up by a sync.
    std::fs::write(
        notes.join("launch.md"),
        "# Launch\n\nThe launch code word is now walnut-meridian.\n",
    )
    .unwrap();
    let body = ask(json!({"action":"sync","name":"notes"})).await;
    assert_eq!(
        body["result"]["structuredContent"]["report"]["updated"],
        json!(1),
        "{body}"
    );
    assert!(archive_text(&app, "launch code word")
        .await
        .contains("walnut-meridian"));

    // Indexing off deletes what came from the folder; the folder stays listed.
    let body = ask(json!({"action":"set_index","name":"notes","index":false})).await;
    assert_eq!(
        body["result"]["structuredContent"]["removedMemories"],
        json!(1),
        "{body}"
    );
    assert_eq!(folders(&body)[0]["index"], json!(false));
    assert!(!archive_text(&app, "launch code word")
        .await
        .contains("walnut-meridian"));

    // Added with indexing in one call, then removed: the memories go, the files stay.
    let body = ask(json!({"action":"remove","name":"notes"})).await;
    assert_eq!(folders(&body), json!([]), "{body}");
    let body = ask(json!({"action":"add","name":"notes","path":notes,"index":true})).await;
    assert_eq!(
        body["result"]["structuredContent"]["report"]["added"],
        json!(1),
        "{body}"
    );
    assert!(archive_text(&app, "launch code word")
        .await
        .contains("walnut-meridian"));
    let body = ask(json!({"action":"remove","name":"notes"})).await;
    assert_eq!(
        body["result"]["structuredContent"]["removedMemories"],
        json!(1),
        "{body}"
    );
    assert_eq!(folders(&body), json!([]));
    assert!(!archive_text(&app, "launch code word")
        .await
        .contains("walnut-meridian"));
    assert!(
        notes.join("launch.md").is_file(),
        "the folder on disk is not touched"
    );
    assert_eq!(ax_memory::vault_folders::load(&root), vec![]);

    // A folder that is gone from disk is still listed, and says so.
    let gone = dir.path().join("short lived");
    std::fs::create_dir_all(&gone).unwrap();
    ask(json!({"action":"add","name":"temp","path":gone})).await;
    std::fs::remove_dir(&gone).unwrap();
    let body = ask(json!({})).await;
    assert_eq!(folders(&body)[0]["exists"], json!(false), "{body}");
    ask(json!({"action":"remove","name":"temp"})).await;

    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_vault_folders",
        json!({"projectPath":"/tmp"}),
    )
    .await;
    assert_eq!(body["error"]["code"], json!(-32602), "{body}");
    assert!(!dir.path().join("beta/.ax/vault-folders.json").exists());

    // The audit trail says which folder was added, by whom.
    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT event_type, subject_id, details FROM security_audit_log WHERE subject_type = 'vault_folder' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    let mine: Vec<(&str, &str)> = rows
        .iter()
        .filter(|r| r.2.contains("key:adm"))
        .map(|r| (r.0.as_str(), r.1.as_str()))
        .collect();
    assert_eq!(
        mine,
        [
            ("vault.added", "notes"),
            ("vault.index_changed", "notes"),
            ("vault.synced", "notes"),
            ("vault.index_changed", "notes"),
            ("vault.removed", "notes"),
            ("vault.added", "notes"),
            ("vault.removed", "notes"),
            ("vault.added", "temp"),
            ("vault.removed", "temp"),
        ],
        "{rows:?}"
    );
    let added = rows
        .iter()
        .find(|r| r.0 == "vault.added" && r.2.contains("key:adm"))
        .unwrap();
    // Compare the parsed path: in the raw JSON, Windows backslashes are escaped.
    let detail: Value = serde_json::from_str(&added.2).unwrap();
    assert_eq!(detail["path"], json!(real.to_str().unwrap()), "{}", added.2);
    assert!(added.2.contains("\"via\":\"remote-mcp\""));
    for actor in ["key:ctx", "key:wr"] {
        assert!(
            rows.iter().any(|r| r.0 == "vault.denied"
                && r.2.contains(&format!("\"actor\":\"{actor}\""))
                && r.2.contains("\"action\":\"add\"")),
            "no refusal recorded for {actor}: {rows:?}"
        );
    }
}

fn git_in(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

// Slice L, L3: the admin grant publishes the bundle to the project's wiki remote.
#[tokio::test]
async fn knowledge_is_published_to_the_wiki_by_the_admin_grant_only() {
    // The commit in the wiki clone needs an author; a build machine may have none.
    static IDENTITY: std::sync::Once = std::sync::Once::new();
    IDENTITY.call_once(|| {
        for (key, value) in [
            ("GIT_AUTHOR_NAME", "Ax test"),
            ("GIT_AUTHOR_EMAIL", "ax-test@example.invalid"),
            ("GIT_COMMITTER_NAME", "Ax test"),
            ("GIT_COMMITTER_EMAIL", "ax-test@example.invalid"),
        ] {
            std::env::set_var(key, value);
        }
    });
    let (dir, app) = fixture().await;
    let root = dir.path().join("alpha");
    let wiki = dir.path().join("team-wiki.git");
    std::fs::create_dir_all(&wiki).unwrap();
    git_in(&wiki, &["init", "--bare", "-q"]);
    let remote = wiki.to_str().unwrap().replace('\\', "/");
    let commits = || {
        std::process::Command::new("git")
            .args(["rev-list", "--all", "--count"])
            .current_dir(&wiki)
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .unwrap()
    };

    // An admin subject of the external provider: its audit rows stay apart from
    // those of the API key the export test uses.
    let admin = jwt("alpha", "ax:context ax:write ax:admin");
    let session = open(&app, "alpha", &admin).await;
    let mut answers = Vec::new();
    let ask = |arguments: Value| {
        let app = app.clone();
        let session = session.clone();
        let admin = admin.clone();
        async move {
            call(
                &app,
                "alpha",
                &admin,
                &session,
                "ax_knowledge_export",
                arguments,
            )
            .await
            .1
        }
    };

    // Switched off, or without a remote: said in status, refused on publish.
    let body = ask(json!({})).await;
    assert_eq!(
        body["result"]["structuredContent"]["wiki"],
        json!({"enabled": false, "remote": false}),
        "{body}"
    );
    let body = ask(json!({"action":"publish"})).await;
    assert_eq!(
        text(&body),
        "Publishing to a wiki is switched off for this project (okf.azdoWiki.enabled in ax.json)"
    );
    std::fs::write(
        root.join("ax.json"),
        r#"{"okf":{"azdoWiki":{"enabled":true}}}"#,
    )
    .unwrap();
    let body = ask(json!({"action":"publish"})).await;
    assert_eq!(
        text(&body),
        "No wiki remote is set for this project (okf.azdoWiki.remote in ax.json)"
    );

    std::fs::write(
        root.join("ax.json"),
        json!({"okf":{"azdoWiki":{"enabled":true,"remote":remote,"subdir":"ax-knowledge"}}})
            .to_string(),
    )
    .unwrap();
    let body = ask(json!({})).await;
    assert_eq!(
        body["result"]["structuredContent"]["wiki"],
        json!({"enabled": true, "remote": true}),
        "{body}"
    );
    answers.push(body.to_string());

    // A credential without the admin grant publishes nothing.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        let other = open(&app, "alpha", secret).await;
        let (status, _) = call(
            &app,
            "alpha",
            secret,
            &other,
            "ax_knowledge_export",
            json!({"action":"publish"}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    // Nothing to publish before an export.
    let body = ask(json!({"action":"publish"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    answers.push(body.to_string());
    ask(json!({"action":"export"})).await;

    // A call cannot name a remote, and the two switches are real booleans.
    for arguments in [
        json!({"action":"publish","remote":"https://attacker.example/wiki.git"}),
        json!({"action":"publish","subdir":"../.."}),
        json!({"action":"publish","dry_run":"yes"}),
        json!({"action":"publish","no_push":1}),
    ] {
        let body = ask(arguments.clone()).await;
        assert_eq!(
            body["result"]["isError"],
            json!(true),
            "{arguments}: {body}"
        );
        answers.push(body.to_string());
    }
    assert_eq!(commits(), "0");

    // A dry run says what would be copied and changes nothing.
    let body = ask(json!({"action":"publish","dry_run":true})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let got = &body["result"]["structuredContent"];
    assert_eq!(got["dryRun"], json!(true), "{body}");
    assert!(
        got["filesCopied"].as_u64().is_some_and(|n| n >= 1),
        "{body}"
    );
    assert_eq!(
        (got["committed"].clone(), got["pushed"].clone()),
        (json!(false), json!(false))
    );
    assert_eq!(got["subdir"], json!("ax-knowledge"));
    assert_eq!(commits(), "0");
    answers.push(body.to_string());

    // The real thing commits and pushes to the project's remote.
    let body = ask(json!({"action":"publish"})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let got = &body["result"]["structuredContent"];
    assert_eq!(
        (
            got["committed"].clone(),
            got["pushed"].clone(),
            got["dryRun"].clone()
        ),
        (json!(true), json!(true), json!(false)),
        "{body}"
    );
    assert_eq!(commits(), "1");
    assert!(
        git_in(&wiki, &["ls-tree", "-r", "--name-only", "HEAD"]).contains("ax-knowledge/index.md")
    );
    answers.push(body.to_string());
    // Nothing new: nothing is committed or pushed again.
    let body = ask(json!({"action":"publish"})).await;
    let got = &body["result"]["structuredContent"];
    assert_eq!(
        (got["committed"].clone(), got["pushed"].clone()),
        (json!(false), json!(false)),
        "{body}"
    );
    assert_eq!(commits(), "1");
    answers.push(body.to_string());

    // A remote that cannot be reached is an answer without its address.
    let secret_remote = "https://user:hunter2@wiki.invalid/secret-wiki.git";
    std::fs::remove_dir_all(root.join(".ax/okf-wiki")).ok();
    std::fs::write(
        root.join("ax.json"),
        json!({"okf":{"azdoWiki":{"enabled":true,"remote":secret_remote,"local":".ax/other-wiki"}}}).to_string(),
    )
    .unwrap();
    let body = ask(json!({"action":"publish"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    answers.push(body.to_string());

    let here = dir.path().to_str().unwrap();
    for answer in &answers {
        assert!(!answer.contains(here), "{answer}");
        assert!(
            !answer.contains("hunter2") && !answer.contains("wiki.invalid"),
            "{answer}"
        );
        assert!(!answer.contains("team-wiki"), "{answer}");
    }

    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT event_type, details FROM security_audit_log WHERE subject_type = 'knowledge_export' AND event_type LIKE 'knowledge.publish%' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2, "the dry run is not a publication: {rows:?}");
    assert!(
        rows[0].1.contains("\"pushed\":true") && rows[0].1.contains("\"via\":\"remote-mcp\""),
        "{}",
        rows[0].1
    );
    assert!(rows[1].1.contains("\"pushed\":false"), "{}", rows[1].1);
    for (_, details) in &rows {
        assert!(
            !details.contains("team-wiki") && !details.contains(here),
            "{details}"
        );
    }
    let denied: Vec<(String,)> = sqlx::query_as("SELECT details FROM security_audit_log WHERE event_type = 'knowledge.denied' AND details LIKE '%\"action\":\"publish\"%'")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(denied.len() >= 2, "{denied:?}");
}

// Slice L, L4: the admin grant stops the server, on purpose and on the record.
#[tokio::test]
async fn the_server_is_stopped_by_the_admin_grant_and_only_when_confirmed() {
    let (stop, stopping) = tokio::sync::watch::channel(false);
    let (_dir, app) = fixture_with(move |state| state.with_shutdown(stop)).await;

    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_server".to_string()));
        let session = open(&app, "alpha", secret).await;
        let (status, body) = call(
            &app,
            "alpha",
            secret,
            &session,
            "ax_server",
            json!({"action":"stop","confirm":true}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }
    assert!(!*stopping.borrow(), "a refused call stopped nothing");

    // Another identity than the API key, so this test's audit rows stand apart.
    let admin = jwt("alpha", "ax:context ax:write ax:admin");
    let session = open(&app, "alpha", &admin).await;
    let ask = |arguments: Value| {
        let app = app.clone();
        let session = session.clone();
        let admin = admin.clone();
        async move {
            call(&app, "alpha", &admin, &session, "ax_server", arguments)
                .await
                .1
        }
    };

    let body = ask(json!({})).await;
    assert_eq!(
        body["result"]["structuredContent"]["canStop"],
        json!(true),
        "{body}"
    );
    assert_eq!(
        body["result"]["structuredContent"]["projects"],
        json!(2),
        "it serves both projects: {body}"
    );
    assert!(!*stopping.borrow());

    // Without the confirmation it explains and stops nothing.
    for arguments in [
        json!({"action":"stop"}),
        json!({"action":"stop","confirm":false}),
        json!({"action":"stop","confirm":"true"}),
        json!({"action":"stop","confirm":1}),
        json!({"action":"restart","confirm":true}),
        json!({"action":"stop","confirm":true,"force":true}),
    ] {
        let body = ask(arguments.clone()).await;
        assert_eq!(
            body["result"]["isError"],
            json!(true),
            "{arguments}: {body}"
        );
        assert!(!*stopping.borrow(), "{arguments}");
    }
    let body = ask(json!({"action":"stop"})).await;
    assert!(text(&body).contains("confirm: true"), "{}", text(&body));
    assert!(
        text(&body).contains("cannot be started again"),
        "{}",
        text(&body)
    );

    let body = ask(json!({"action":"stop","confirm":true})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(body["result"]["structuredContent"]["stopping"], json!(true));
    assert!(*stopping.borrow(), "the shutdown was asked for");

    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT event_type, details FROM security_audit_log WHERE subject_type = 'server' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        rows.iter().filter(|r| r.0 == "server.stopped").count(),
        1,
        "{rows:?}"
    );
    let stopped = rows.iter().find(|r| r.0 == "server.stopped").unwrap();
    assert!(
        stopped.1.contains("\"via\":\"remote-mcp\"") && stopped.1.contains("\"project\":\"alpha\""),
        "{}",
        stopped.1
    );
    assert!(
        rows.iter().filter(|r| r.0 == "server.denied").count() >= 2,
        "{rows:?}"
    );

    // A server that was not started with a way to stop says so.
    let (_dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_server", json!({})).await;
    assert_eq!(
        body["result"]["structuredContent"]["canStop"],
        json!(false),
        "{body}"
    );
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_server",
        json!({"action":"stop","confirm":true}),
    )
    .await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    assert_eq!(text(&body), "This server cannot be stopped from here");
}

fn stage_rule(root: &std::path::Path, id: &str, body: &str) -> String {
    let raw =
        format!("---\nid: {id}\nlevel: INFO\nalwaysApply: true\nstatus: pending\n---\n{body}\n");
    let dir = ax_policy::ensure_pending_dirs(root).unwrap().join("rules");
    std::fs::write(dir.join(format!("{id}.mdc")), &raw).unwrap();
    raw
}

// Slice I: received rules wait in a queue; the admin grant sees both versions and decides.
#[tokio::test]
async fn received_rules_are_reviewed_by_the_admin_grant_on_the_text_that_was_shown() {
    let (dir, app) = fixture().await;
    let root = dir.path().join("alpha");
    stage_rule(&root, "launch-rule", "Say tangerine before every launch.");

    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_policy_review".to_string()));
        let session = open(&app, "alpha", secret).await;
        for arguments in [
            json!({}),
            json!({"action":"approve","id":"launch-rule","expected_incoming":"x"}),
        ] {
            let (status, _) = call(
                &app,
                "alpha",
                secret,
                &session,
                "ax_policy_review",
                arguments,
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
    }

    // Its own identity, so this test's audit rows stand apart.
    let admin = jwt("alpha", "ax:context ax:write ax:admin");
    let session = open(&app, "alpha", &admin).await;
    let ask = |arguments: Value| {
        let app = app.clone();
        let session = session.clone();
        let admin = admin.clone();
        async move {
            call(
                &app,
                "alpha",
                &admin,
                &session,
                "ax_policy_review",
                arguments,
            )
            .await
            .1
        }
    };
    let here = dir.path().to_str().unwrap().to_owned();
    let items = |body: &Value| body["result"]["structuredContent"]["items"].clone();

    // The queue: what waits and what approving would do, without the texts or a path.
    let body = ask(json!({})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let list = items(&body);
    assert_eq!(list.as_array().map(Vec::len), Some(1), "{body}");
    assert_eq!(
        (
            list[0]["kind"].clone(),
            list[0]["id"].clone(),
            list[0]["effect"].clone()
        ),
        (json!("rule"), json!("launch-rule"), json!("new")),
        "{body}"
    );
    assert!(list[0]["origin"].is_string());
    for hidden in ["path", "incomingContent", "currentContent"] {
        assert!(
            list[0].get(hidden).is_none(),
            "{hidden} in the queue: {body}"
        );
    }
    assert!(!body.to_string().contains(&here), "{body}");
    assert_eq!(
        body["result"]["structuredContent"]["invalid"],
        json!([]),
        "{body}"
    );

    // A staged file that is not a valid rule is not hidden: it is listed as unreadable.
    let broken = ax_policy::ensure_pending_dirs(&root)
        .unwrap()
        .join("rules/broken-rule.mdc");
    std::fs::write(&broken, "---\nid: broken-rule\nlevel: NOPE\n---\nBody.\n").unwrap();
    let body = ask(json!({})).await;
    let invalid = body["result"]["structuredContent"]["invalid"].clone();
    assert_eq!(invalid.as_array().map(Vec::len), Some(1), "{body}");
    assert_eq!(
        (invalid[0]["kind"].clone(), invalid[0]["id"].clone()),
        (json!("rule"), json!("broken-rule")),
        "{body}"
    );
    assert!(
        invalid[0]["error"].as_str().is_some_and(|e| !e.is_empty()),
        "{body}"
    );
    assert!(
        invalid[0].get("path").is_none() && !body.to_string().contains(&here),
        "{body}"
    );
    assert_eq!(
        items(&body).as_array().map(Vec::len),
        Some(1),
        "the valid item is still listed"
    );
    std::fs::remove_file(&broken).unwrap();

    // One item: the received text, and nothing active yet.
    let body = ask(json!({"action":"show","id":"launch-rule"})).await;
    let shown = body["result"]["structuredContent"].clone();
    let incoming = shown["incomingContent"].as_str().unwrap().to_owned();
    assert!(
        incoming.contains("Say tangerine before every launch."),
        "{body}"
    );
    assert_eq!(shown["currentContent"], Value::Null);
    assert!(
        shown.get("path").is_none() && !body.to_string().contains(&here),
        "{body}"
    );

    // Nobody decides on a text they did not see.
    for (arguments, message) in [
        (
            json!({"action":"approve","id":"launch-rule"}),
            "expected_incoming is required",
        ),
        (
            json!({"action":"reject","id":"launch-rule"}),
            "expected_incoming is required",
        ),
        (
            json!({"action":"approve","id":"launch-rule","expected_incoming":7}),
            "expected_incoming is required",
        ),
        (
            json!({"action":"approve","id":"launch-rule","expected_incoming":"another text"}),
            "Policy changed since inspection",
        ),
        (
            json!({"action":"reject","id":"launch-rule","expected_incoming":"another text"}),
            "Policy changed since inspection",
        ),
        (
            json!({"action":"approve","id":"launch-rule","kind":"skill","expected_incoming":incoming}),
            "no longer pending",
        ),
        (
            json!({"action":"approve","id":"nobody","expected_incoming":incoming}),
            "no longer pending",
        ),
        (json!({"action":"show","id":"nobody"}), "no longer pending"),
        (json!({"action":"show"}), "id is required"),
        (
            json!({"action":"approve","id":"../x","expected_incoming":incoming}),
            "no longer pending",
        ),
        (
            json!({"action":"merge","id":"launch-rule"}),
            "unknown action",
        ),
        (
            json!({"action":"approve","id":"launch-rule","expected_incoming":incoming,"force":true}),
            "unknown argument",
        ),
    ] {
        let body = ask(arguments.clone()).await;
        assert_eq!(
            body["result"]["isError"],
            json!(true),
            "{arguments}: {body}"
        );
        assert!(
            text(&body).contains(message),
            "{arguments}: {}",
            text(&body)
        );
    }
    // The staged text changes after it was shown: the old approval is refused.
    stage_rule(&root, "launch-rule", "Say walnut before every launch.");
    let body =
        ask(json!({"action":"approve","id":"launch-rule","expected_incoming":incoming})).await;
    assert!(
        text(&body).contains("Policy changed since inspection"),
        "{body}"
    );
    assert_eq!(
        items(&ask(json!({})).await)[0]["effect"],
        json!("new"),
        "nothing became active"
    );

    // Approved on the text that is there now: active, and gone from the queue.
    let body = ask(json!({"action":"show","id":"launch-rule"})).await;
    let incoming = body["result"]["structuredContent"]["incomingContent"]
        .as_str()
        .unwrap()
        .to_owned();
    let body =
        ask(json!({"action":"approve","id":"launch-rule","expected_incoming":incoming})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(
        body["result"]["structuredContent"]["decision"],
        json!({"ok":true,"kind":"rule","id":"launch-rule","action":"approve"}),
        "{body}"
    );
    assert_eq!(items(&body), json!([]), "{body}");
    // The same text received again is a duplicate of what is active now.
    stage_rule(&root, "launch-rule", "Say walnut before every launch.");
    assert_eq!(
        items(&ask(json!({})).await)[0]["effect"],
        json!("duplicate")
    );

    // Another version is a replacement; approving it needs the active text as it was shown.
    stage_rule(&root, "launch-rule", "Say cedar before every launch.");
    let body = ask(json!({"action":"show","id":"launch-rule","kind":"rule"})).await;
    let shown = body["result"]["structuredContent"].clone();
    assert_eq!(shown["effect"], json!("replacement"), "{body}");
    assert_eq!(shown["changedFields"], json!(["body"]));
    let incoming = shown["incomingContent"].as_str().unwrap().to_owned();
    let current = shown["currentContent"].as_str().unwrap().to_owned();
    assert!(
        current.contains("walnut") && incoming.contains("cedar"),
        "{body}"
    );
    for wrong in [
        json!({"action":"approve","id":"launch-rule","expected_incoming":incoming}),
        json!({"action":"approve","id":"launch-rule","expected_incoming":incoming,"expected_current":"something else"}),
    ] {
        let body = ask(wrong).await;
        assert!(
            text(&body).contains("Policy changed since inspection"),
            "{body}"
        );
    }
    // Rejected: the received version goes, the active one stays.
    let body =
        ask(json!({"action":"reject","id":"launch-rule","expected_incoming":incoming})).await;
    assert_eq!(
        body["result"]["structuredContent"]["decision"]["action"],
        json!("reject"),
        "{body}"
    );
    assert_eq!(items(&body), json!([]));
    stage_rule(&root, "launch-rule", "Say walnut before every launch.");
    assert_eq!(
        items(&ask(json!({})).await)[0]["effect"],
        json!("duplicate"),
        "walnut is still the active version"
    );
    // And a replacement approved with both texts as shown becomes the active one.
    stage_rule(&root, "launch-rule", "Say cedar before every launch.");
    let shown = ask(json!({"action":"show","id":"launch-rule"})).await["result"]
        ["structuredContent"]
        .clone();
    let body = ask(json!({"action":"approve","id":"launch-rule","expected_incoming":shown["incomingContent"],"expected_current":shown["currentContent"]})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    stage_rule(&root, "launch-rule", "Say cedar before every launch.");
    assert_eq!(
        items(&ask(json!({})).await)[0]["effect"],
        json!("duplicate")
    );

    let (_, body) = call(
        &app,
        "alpha",
        &admin,
        &session,
        "ax_policy_review",
        json!({"projectPath":"/tmp"}),
    )
    .await;
    assert_eq!(body["error"]["code"], json!(-32602), "{body}");

    // The audit trail: each decision with its effect, never the text.
    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT event_type, subject_id, details FROM security_audit_log WHERE subject_type = 'policy_review' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    let decisions: Vec<(&str, &str)> = rows
        .iter()
        .filter(|r| r.0 != "policy.review_denied")
        .map(|r| (r.0.as_str(), r.1.as_str()))
        .collect();
    assert_eq!(
        decisions,
        [
            ("policy.review_approved", "launch-rule"),
            ("policy.review_rejected", "launch-rule"),
            ("policy.review_approved", "launch-rule")
        ],
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|r| r.0 == "policy.review_approved" && r.2.contains("\"effect\":\"new\"")),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|r| r.0 == "policy.review_approved" && r.2.contains("\"effect\":\"replacement\"")),
        "{rows:?}"
    );
    for (_, _, details) in &rows {
        assert!(details.contains("\"via\":\"remote-mcp\""), "{details}");
        for word in ["tangerine", "walnut", "cedar"] {
            assert!(!details.contains(word), "{details}");
        }
    }
    assert!(
        rows.iter()
            .filter(|r| r.0 == "policy.review_denied")
            .count()
            >= 4,
        "{rows:?}"
    );
}

// Slice J: the admin grant exports and imports the policy pack, and builds,
// previews and restores a zip package of chosen rules.
#[tokio::test]
async fn the_policy_pack_and_zip_packages_are_handled_by_the_admin_grant() {
    let (dir, app) = fixture().await;
    let root = dir.path().join("alpha");
    let here = dir.path().to_str().unwrap().to_owned();
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_policy_pack".to_string()));
        let session = open(&app, "alpha", secret).await;
        for arguments in [json!({}), json!({"action":"import","force":true})] {
            let (status, _) =
                call(&app, "alpha", secret, &session, "ax_policy_pack", arguments).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
    }

    let session = open(&app, "alpha", ADMIN_KEY).await;
    let rule = |body: &str| {
        json!({"action":"save","kind":"rule","item":{
            "frontmatter": {"id": "pack-rule", "level": "INFO", "triggers": ["packword"], "scope": "project", "tags": ["shared"]},
            "body": body,
        }})
    };
    let (_, saved) = manage(&app, &session, rule("# Pack rule\n\nFirst version.")).await;
    assert!(!is_error(&saved), "{saved}");
    let admin = jwt("alpha", "ax:context ax:write ax:admin");
    let pack_session = open(&app, "alpha", &admin).await;
    let mut answers = Vec::new();
    let ask = |arguments: Value| {
        let app = app.clone();
        let session = pack_session.clone();
        let admin = admin.clone();
        async move {
            call(&app, "alpha", &admin, &session, "ax_policy_pack", arguments)
                .await
                .1
        }
    };

    // The pack: status, export, import.
    let body = ask(json!({})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let status = body["result"]["structuredContent"].clone();
    assert!(
        status["packPath"]
            .as_str()
            .is_some_and(|p| !p.starts_with('/') && !p.contains(&here)),
        "{body}"
    );
    assert_eq!(status["rulesInPack"], json!(0), "{body}");
    answers.push(body.to_string());
    let body = ask(json!({"action":"export"})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert!(
        body["result"]["structuredContent"]["rulesExported"]
            .as_u64()
            .is_some(),
        "{body}"
    );
    answers.push(body.to_string());
    let after = ask(json!({})).await;
    assert_eq!(
        after["result"]["structuredContent"]["hasManifest"],
        json!(true),
        "{after}"
    );
    let body = ask(json!({"action":"import"})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert!(
        body["result"]["structuredContent"]["conflicts"]
            .as_u64()
            .is_some(),
        "{body}"
    );
    answers.push(body.to_string());
    let body = ask(json!({"action":"import","force":"yes"})).await;
    assert_eq!(text(&body), "force must be true or false");

    // A zip package of one rule.
    for (arguments, message) in [
        (
            json!({"action":"package_create","rule_ids":["pack-rule"]}),
            "name is required",
        ),
        (json!({"action":"package_create","name":"Team pack"}), ""),
        (
            json!({"action":"package_create","name":"Team pack","rule_ids":"pack-rule"}),
            "rule_ids must be a list of text",
        ),
        (
            json!({"action":"package_preview"}),
            "zip_base64 is required",
        ),
        (
            json!({"action":"package_preview","zip_base64":"@@@"}),
            "zip_base64 is not valid base64",
        ),
        (
            json!({"action":"package_preview","zip_base64":"aGVsbG8="}),
            "",
        ),
        (
            json!({"action":"package_restore","zip_base64":"aGVsbG8=","decisions":["x"]}),
            "decisions must be an object",
        ),
        (json!({"action":"anything"}), "unknown action"),
        (
            json!({"action":"export","out":"/tmp/elsewhere"}),
            "unknown argument",
        ),
    ] {
        let body = ask(arguments.clone()).await;
        assert_eq!(
            body["result"]["isError"],
            json!(true),
            "{arguments}: {body}"
        );
        assert!(
            text(&body).contains(message),
            "{arguments}: {}",
            text(&body)
        );
        answers.push(body.to_string());
    }
    let body = ask(json!({"action":"package_create","name":"Team pack","description":"For the team","rule_ids":["pack-rule"]})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let created = body["result"]["structuredContent"].clone();
    let zip = created["zip_base64"].as_str().unwrap().to_owned();
    assert!(
        created["filename"].as_str().unwrap().ends_with(".zip"),
        "{body}"
    );
    assert!(created["bytes"].as_u64().is_some_and(|n| n > 0));

    // The same content is identical; after a local change it differs, and the diff shows it.
    let body = ask(json!({"action":"package_preview","zip_base64":zip})).await;
    let items = body["result"]["structuredContent"]["items"].clone();
    assert_eq!(
        (
            items[0]["kind"].clone(),
            items[0]["id"].clone(),
            items[0]["compare"].clone()
        ),
        (json!("rule"), json!("pack-rule"), json!("identical")),
        "{body}"
    );
    answers.push(body.to_string());
    let (_, saved) = manage(&app, &session, rule("# Pack rule\n\nSecond version.")).await;
    assert!(!is_error(&saved), "{saved}");
    let body = ask(json!({"action":"package_preview","zip_base64":zip})).await;
    assert_ne!(
        body["result"]["structuredContent"]["items"][0]["compare"],
        json!("identical"),
        "{body}"
    );
    let body =
        ask(json!({"action":"package_diff","zip_base64":zip,"kind":"rule","id":"pack-rule"})).await;
    let unified = body["result"]["structuredContent"]["unified"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    assert!(
        unified.contains("First version.") && unified.contains("Second version."),
        "{body}"
    );
    answers.push(body.to_string());
    let body =
        ask(json!({"action":"package_diff","zip_base64":zip,"kind":"other","id":"pack-rule"}))
            .await;
    assert_eq!(text(&body), "kind must be rule or skill");

    // Skip leaves the local version; overwrite brings the packaged one back.
    let file = root.join(".agents/rules/pack-rule.mdc");
    let body = ask(
        json!({"action":"package_restore","zip_base64":zip,"decisions":{"rule:pack-rule":"skip"}}),
    )
    .await;
    assert_eq!(
        body["result"]["structuredContent"]["written"],
        json!([]),
        "{body}"
    );
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("Second version."));
    let body = ask(json!({"action":"package_restore","zip_base64":zip,"decisions":{"rule:pack-rule":"overwrite"}})).await;
    assert_eq!(
        body["result"]["structuredContent"]["written"],
        json!(["rule:pack-rule"]),
        "{body}"
    );
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("First version."));
    answers.push(body.to_string());
    let body = ask(json!({"action":"package_preview","zip_base64":zip})).await;
    assert_eq!(
        body["result"]["structuredContent"]["items"][0]["compare"],
        json!("identical"),
        "{body}"
    );

    for answer in &answers {
        assert!(!answer.contains(&here), "{answer}");
    }
    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT event_type, details FROM security_audit_log WHERE subject_type = 'policy_pack' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    let mine: Vec<&str> = rows
        .iter()
        .filter(|r| r.0 != "policy_pack.denied")
        .map(|r| r.0.as_str())
        .collect();
    assert_eq!(
        mine,
        [
            "policy_pack.exported",
            "policy_pack.imported",
            "policy_package.created",
            "policy_package.restored",
            "policy_package.restored"
        ],
        "{rows:?}"
    );
    for (_, details) in &rows {
        assert!(
            details.contains("\"via\":\"remote-mcp\"") && !details.contains(&here),
            "{details}"
        );
        assert!(
            !details.contains("First version") && !details.contains("Second version"),
            "{details}"
        );
    }
    assert!(rows.iter().filter(|r| r.0 == "policy_pack.denied").count() >= 4);
}

// Slice K: the admin grant reads and saves the share settings and starts a sync.
// The Microsoft actions are not called here: they act on this computer's own
// account store and on Microsoft's servers.
#[tokio::test]
async fn policy_sharing_is_set_up_by_the_admin_grant_and_never_returns_a_token() {
    let (dir, app) = fixture().await;
    let here = dir.path().to_str().unwrap().to_owned();
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_policy_share".to_string()));
        let session = open(&app, "alpha", secret).await;
        for arguments in [json!({}), json!({"action":"ms_sign_out"})] {
            let (status, _) = call(
                &app,
                "alpha",
                secret,
                &session,
                "ax_policy_share",
                arguments,
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
    }

    let admin = jwt("alpha", "ax:context ax:write ax:admin");
    let session = open(&app, "alpha", &admin).await;
    let ask = |arguments: Value| {
        let app = app.clone();
        let session = session.clone();
        let admin = admin.clone();
        async move {
            call(
                &app,
                "alpha",
                &admin,
                &session,
                "ax_policy_share",
                arguments,
            )
            .await
            .1
        }
    };

    let body = ask(json!({})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let got = body["result"]["structuredContent"].clone();
    assert!(got["config"]["provider"].is_string(), "{body}");
    assert!(
        got["config"]["github"].get("token").is_none(),
        "a token is never returned: {body}"
    );
    assert!(
        got["sync"].is_object() && got["microsoft"].is_object(),
        "{body}"
    );
    assert!(!body.to_string().contains(&here), "{body}");

    for (arguments, message) in [
        (json!({"action":"set_config"}), "config is required"),
        (
            json!({"action":"set_config","config":"x"}),
            "config is required",
        ),
        (
            json!({"action":"set_config","config":{"provider":"carrier-pigeon"}}),
            "not a valid share configuration",
        ),
        (
            json!({"action":"sync","direction":"sideways"}),
            "direction must be pull, push or both",
        ),
        (json!({"action":"ms_set_client"}), "client_id is required"),
        (
            json!({"action":"ms_set_client","client_id":"  "}),
            "client_id is required",
        ),
        (json!({"action":"anything"}), "unknown action"),
        (
            json!({"action":"sync","remote":"https://elsewhere.example"}),
            "unknown argument",
        ),
    ] {
        let body = ask(arguments.clone()).await;
        assert_eq!(
            body["result"]["isError"],
            json!(true),
            "{arguments}: {body}"
        );
        assert!(
            text(&body).contains(message),
            "{arguments}: {}",
            text(&body)
        );
    }

    // Saved settings are read back, in the project.
    let mut config = got["config"].clone();
    config["provider"] = json!("github");
    config["autoSyncMinutes"] = json!(45);
    config["github"]["repoUrl"] = json!(dir.path().join("no-such-repo.git"));
    let body = ask(json!({"action":"set_config","config":config})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let saved = body["result"]["structuredContent"]["config"].clone();
    assert_eq!(
        (saved["provider"].clone(), saved["autoSyncMinutes"].clone()),
        (json!("github"), json!(45)),
        "{body}"
    );
    assert!(saved["github"].get("token").is_none(), "{body}");
    assert_eq!(
        ask(json!({})).await["result"]["structuredContent"]["config"]["autoSyncMinutes"],
        json!(45)
    );

    // A sync against a repository that is not there fails as an answer.
    let body = ask(json!({"action":"sync","direction":"pull"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");

    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT event_type, details FROM security_audit_log WHERE subject_type = 'policy_share' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        rows.iter()
            .filter(|r| r.0 == "policy_share.config_changed")
            .count(),
        1,
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|r| r.0 == "policy_share.config_changed" && r.1.contains("\"tokenGiven\":false")),
        "{rows:?}"
    );
    assert_eq!(
        rows.iter().filter(|r| r.0 == "policy_share.synced").count(),
        0,
        "a failed sync is not recorded as one"
    );
    assert!(
        rows.iter().filter(|r| r.0 == "policy_share.denied").count() >= 4,
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|r| r.0 == "policy_share.denied" && r.1.contains("\"action\":\"ms_sign_out\"")),
        "{rows:?}"
    );
}

// Slice M: the admin grant sees who is signed in to the Command Center and
// ends sessions and passkeys, but never the last way an owner can sign in.
#[tokio::test]
async fn command_center_sign_ins_are_listed_and_revoked_by_the_admin_grant() {
    let (_dir, app) = fixture().await;
    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    for (id, name, role) in [
        ("login-owner", "Olive Owner", "owner"),
        ("login-ann", "Ann Member", "member"),
    ] {
        sqlx::query(
            "INSERT INTO team_members (id, display_name, role, status) VALUES (?, ?, ?, 'active')",
        )
        .bind(id)
        .bind(name)
        .bind(role)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, member, expires) in [
        ("sess-ann-1", "login-ann", 3600),
        ("sess-ann-2", "login-ann", 3600),
        ("sess-owner", "login-owner", 3600),
        ("sess-old", "login-ann", -10),
    ] {
        sqlx::query("INSERT INTO web_sessions (id, token_hash, member_id, expires_at) VALUES (?, ?, ?, unixepoch() + ?)")
            .bind(id).bind(format!("hash-{id}")).bind(member).bind(expires).execute(&pool).await.unwrap();
    }
    for (id, member, label) in [
        ("pk-owner-only", "login-owner", "Olive's laptop"),
        ("pk-ann-1", "login-ann", "Ann's phone"),
    ] {
        sqlx::query("INSERT INTO web_passkeys (id, member_id, credential_id, credential_json, label) VALUES (?, ?, ?, '{}', ?)")
            .bind(id).bind(member).bind(format!("cred-{id}")).bind(label).execute(&pool).await.unwrap();
    }

    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_login".to_string()));
        let session = open(&app, "alpha", secret).await;
        let (status, _) = call(
            &app,
            "alpha",
            secret,
            &session,
            "ax_login",
            json!({"action":"revoke_session","id":"sess-ann-1"}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    let admin = jwt("alpha", "ax:context ax:write ax:admin");
    let session = open(&app, "alpha", &admin).await;
    let ask = |arguments: Value| {
        let app = app.clone();
        let session = session.clone();
        let admin = admin.clone();
        async move {
            call(&app, "alpha", &admin, &session, "ax_login", arguments)
                .await
                .1
        }
    };
    let ids = |body: &Value, list: &str| -> Vec<String> {
        let mut ids: Vec<String> = body["result"]["structuredContent"][list]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .filter(|id| id.starts_with("sess-") || id.starts_with("pk-"))
            .collect();
        ids.sort();
        ids
    };

    // Active sessions only, with the member's name; never a token or a token hash.
    let body = ask(json!({})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(
        ids(&body, "sessions"),
        ["sess-ann-1", "sess-ann-2", "sess-owner"],
        "{body}"
    );
    assert_eq!(ids(&body, "passkeys"), ["pk-ann-1", "pk-owner-only"]);
    let ann = body["result"]["structuredContent"]["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "sess-ann-1")
        .unwrap()
        .clone();
    assert_eq!(
        (ann["member_id"].clone(), ann["member"].clone()),
        (json!("login-ann"), json!("Ann Member"))
    );
    assert!(
        !body.to_string().contains("hash-sess") && !body.to_string().contains("cred-pk"),
        "{body}"
    );

    for (arguments, message) in [
        (json!({"action":"revoke_session"}), "id is required"),
        (
            json!({"action":"revoke_session","id":"nobody"}),
            "No such active session",
        ),
        (
            json!({"action":"revoke_session","id":"sess-old"}),
            "No such active session",
        ),
        (
            json!({"action":"revoke_member_sessions"}),
            "member_id is required",
        ),
        (
            json!({"action":"revoke_member_sessions","member_id":"nobody"}),
            "no active session",
        ),
        (
            json!({"action":"revoke_passkey","id":"nobody"}),
            "No such passkey",
        ),
        (json!({"action":"add_passkey","id":"x"}), "unknown action"),
        (
            json!({"action":"revoke_session","id":"sess-ann-1","all":true}),
            "unknown argument",
        ),
    ] {
        let body = ask(arguments.clone()).await;
        assert_eq!(
            body["result"]["isError"],
            json!(true),
            "{arguments}: {body}"
        );
        assert!(
            text(&body).contains(message),
            "{arguments}: {}",
            text(&body)
        );
    }

    // One session ends; the others stay.
    let body = ask(json!({"action":"revoke_session","id":"sess-ann-1"})).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(ids(&body, "sessions"), ["sess-ann-2", "sess-owner"]);
    // Every session of one member ends; another member's does not.
    sqlx::query("INSERT INTO web_sessions (id, token_hash, member_id, expires_at) VALUES ('sess-ann-3', 'hash-3', 'login-ann', unixepoch() + 3600)").execute(&pool).await.unwrap();
    let body = ask(json!({"action":"revoke_member_sessions","member_id":"login-ann"})).await;
    assert_eq!(ids(&body, "sessions"), ["sess-owner"], "{body}");

    // A member's passkey goes; the only passkey of an active owner without a password stays.
    let body = ask(json!({"action":"revoke_passkey","id":"pk-ann-1"})).await;
    assert_eq!(ids(&body, "passkeys"), ["pk-owner-only"], "{body}");
    let body = ask(json!({"action":"revoke_passkey","id":"pk-owner-only"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    assert!(
        text(&body).contains("last way this owner can sign in"),
        "{}",
        text(&body)
    );
    assert_eq!(ids(&ask(json!({})).await, "passkeys"), ["pk-owner-only"]);
    // With a second passkey the first can go.
    sqlx::query("INSERT INTO web_passkeys (id, member_id, credential_id, credential_json, label) VALUES ('pk-owner-2', 'login-owner', 'cred-2', '{}', 'Key')").execute(&pool).await.unwrap();
    let body = ask(json!({"action":"revoke_passkey","id":"pk-owner-only"})).await;
    assert_eq!(ids(&body, "passkeys"), ["pk-owner-2"], "{body}");

    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT event_type, subject_id, details FROM security_audit_log WHERE event_type LIKE 'web_auth.%' AND details LIKE '%remote-mcp%' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    let mine: Vec<(&str, &str)> = rows
        .iter()
        .filter(|r| r.0 != "web_auth.remote_denied")
        .map(|r| (r.0.as_str(), r.1.as_str()))
        .collect();
    assert_eq!(
        mine,
        [
            ("web_auth.session_revoked", "sess-ann-1"),
            ("web_auth.sessions_revoked", "login-ann"),
            ("web_auth.passkey_revoked", "pk-ann-1"),
            ("web_auth.passkey_revoked", "pk-owner-only")
        ],
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .filter(|r| r.0 == "web_auth.remote_denied")
            .count()
            >= 2,
        "{rows:?}"
    );
}

/// Switches the optional orchestration module on for this test process. The
/// machine config is shared by every test here, so it is only ever switched
/// on; a test that needs it off restricts its own project (`ax.json`).
fn orchestration_on_for_the_machine() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let home = common::isolate_process().join("home").join(".ax");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join("config.json"),
            r#"{"orchestration":{"enabled":true}}"#,
        )
        .unwrap();
    });
}

/// `ax_orchestration` is an admin tool: it lists and changes agents for the
/// project of the connection, and a weaker credential cannot reach it.
#[cfg(feature = "orchestration")]
#[tokio::test]
async fn orchestration_is_listed_and_callable_with_the_admin_grant_only() {
    orchestration_on_for_the_machine();
    let (_dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_orchestration",
        json!({"action":"vendors"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(body["result"]["isError"], json!(true), "{body}");
    let vendors = &body["result"]["structuredContent"]["matrix"]["vendors"];
    assert_eq!(vendors.as_array().map(Vec::len), Some(24), "{body}");
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_orchestration",
        json!({"action":"agents"}),
    )
    .await;
    assert_eq!(
        body["result"]["structuredContent"]["agents"],
        json!([]),
        "{body}"
    );
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_orchestration",
        json!({"action":"nonsense"}),
    )
    .await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    let write = open(&app, "alpha", WRITE_KEY).await;
    let (status, _) = call(
        &app,
        "alpha",
        WRITE_KEY,
        &write,
        "ax_orchestration",
        json!({"action":"agents"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// SPEC-05 X18: a change made over the remote API is audited as the
/// credential that made it, not as a fixed "admin".
#[cfg(feature = "orchestration")]
#[tokio::test]
async fn orchestration_changes_are_audited_as_the_credential() {
    orchestration_on_for_the_machine();
    let (dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    for args in [
        json!({"action":"templateInstall","id":"code-reviewer"}),
        json!({"action":"agentEnable","id":"code-reviewer"}),
    ] {
        let (_, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_orchestration", args).await;
        assert_eq!(body["result"]["isError"], json!(false), "{body}");
    }
    let db = ax_db::Database::open(&dir.path().join("alpha").join(".ax").join("ax.db"))
        .await
        .unwrap();
    let actors: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT actor FROM orch_audit WHERE subject = 'code-reviewer'")
            .fetch_all(db.pool())
            .await
            .unwrap();
    assert_eq!(actors, vec!["key:adm".to_string()]);
}

/// The editor actions: a schedule and a workflow are checked before they are
/// stored, and a template installs disabled.
#[cfg(feature = "orchestration")]
#[tokio::test]
async fn orchestration_previews_validates_and_installs_templates() {
    orchestration_on_for_the_machine();
    let (_dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let ask = |args: Value| {
        let (app, session) = (&app, &session);
        async move {
            let (_, body) = call(app, "alpha", ADMIN_KEY, session, "ax_orchestration", args).await;
            body["result"].clone()
        }
    };
    let installed = ask(json!({"action":"templateInstall","id":"code-reviewer"})).await;
    assert_eq!(installed["isError"], json!(false), "{installed}");
    assert_eq!(installed["structuredContent"]["enabled"], json!(false));
    let templates = ask(json!({"action":"templates"})).await;
    assert_eq!(
        templates["structuredContent"]["templates"]
            .as_array()
            .map(Vec::len),
        Some(16)
    );
    let preview = ask(json!({"action":"schedulePreview","body":{
        "id":"nightly","agent":"code-reviewer","trigger":{"kind":"cron","expression":"30 2 * * *"}}}))
    .await;
    assert_eq!(
        preview["structuredContent"]["times"]
            .as_array()
            .map(Vec::len),
        Some(60),
        "{preview}"
    );
    let bad = ask(json!({"action":"schedulePreview","body":{
        "id":"nightly","agent":"code-reviewer","trigger":{"kind":"cron","expression":"61 * * * *"}}}))
    .await;
    assert_eq!(bad["isError"], json!(true), "{bad}");
    let cycle = ask(
        json!({"action":"workflowValidate","body":{"id":"f","nodes":[
        {"id":"a","kind":"approval","needs":["b"]},{"id":"b","kind":"approval","needs":["a"]}]}}),
    )
    .await;
    // A verdict with every problem on its node (SPEC-10 U4), as agentValidate.
    assert_eq!(cycle["isError"], json!(false), "{cycle}");
    assert_eq!(cycle["structuredContent"]["valid"], json!(false), "{cycle}");
    let problems = cycle["structuredContent"]["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 2, "{cycle}");
    for (problem, node) in problems.iter().zip(["a", "b"]) {
        assert_eq!(problem["node"], json!(node), "{cycle}");
        assert!(
            problem["message"].as_str().unwrap().contains("cycle"),
            "{cycle}"
        );
    }
    // The installed template is disabled: its node cannot run yet.
    let unready = ask(json!({"action":"workflowValidate","body":{"id":"f","nodes":[
        {"id":"a","kind":"agent","agent":"code-reviewer"},{"id":"b","kind":"approval","needs":["a"]}]}}))
    .await;
    assert_eq!(
        unready["structuredContent"]["valid"],
        json!(false),
        "{unready}"
    );
    assert!(
        unready["structuredContent"]["problems"]
            .to_string()
            .contains("code-reviewer is disabled"),
        "{unready}"
    );
    let valid = ask(
        json!({"action":"workflowValidate","body":{"id":"f","nodes":[
        {"id":"a","kind":"approval"},{"id":"b","kind":"wait","secs":60,"needs":["a"]}]}}),
    )
    .await;
    assert_eq!(
        valid["structuredContent"]["order"],
        json!(["a", "b"]),
        "{valid}"
    );
    let limits = ask(json!({"action":"limitsSet","body":{"maxRunsPerDay":5}})).await;
    // Since 11-B: the project's limit per UTC day (SPEC-11 U3).
    assert_eq!(
        limits["structuredContent"]["limits"][0]["maxRuns"],
        json!(5),
        "{limits}"
    );
    assert_eq!(limits["structuredContent"]["limits"][0]["scope"], "project");
}

/// Agent orchestration as an optional module (agent-orchestration-overhaul
/// SPEC-02): `module` reports it without opening a database; switched off for
/// the project, nothing starts, reading and stopping still answer, and no
/// orchestration table is created; the switch is changed through `ax_settings`.
#[cfg(feature = "orchestration")]
#[tokio::test]
async fn orchestration_follows_the_module_switch_and_creates_nothing_while_off() {
    orchestration_on_for_the_machine();
    let (dir, app) = fixture().await;
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let ask = |tool: &'static str, args: Value| {
        let (app, session) = (&app, &session);
        async move {
            let (status, body) = call(app, "alpha", ADMIN_KEY, session, tool, args).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body["result"].clone()
        }
    };
    let module = ask("ax_orchestration", json!({"action":"module"})).await;
    assert_eq!(
        module["structuredContent"]["module"]["enabled"],
        json!(true),
        "{module}"
    );

    // The project switches it off for itself through the settings tool.
    let saved = ask(
        "ax_settings",
        json!({"action":"set","values":{"orchestration.project.enabled":false}}),
    )
    .await;
    assert_eq!(saved["isError"], json!(false), "{saved}");
    assert_eq!(
        saved["structuredContent"]["status"]["modules"]["orchestration"]["enabled"],
        json!(false),
        "{saved}"
    );
    let module = ask("ax_orchestration", json!({"action":"module"})).await;
    assert_eq!(
        module["structuredContent"]["module"]["enabled"],
        json!(false)
    );
    assert_eq!(
        module["structuredContent"]["module"]["reason"],
        json!("agent orchestration is off for this project")
    );
    // Nothing that starts or changes work is accepted.
    for args in [
        json!({"action":"runStart","id":"code-reviewer"}),
        json!({"action":"scheduleTrigger","id":"nightly"}),
        json!({"action":"runRetry","id":"r1"}),
        json!({"action":"runApprove","id":"r1"}),
        json!({"action":"workflowStart","id":"flow"}),
        json!({"action":"workflowApprove","id":"w1","node":"n"}),
        json!({"action":"templateInstall","id":"code-reviewer"}),
        json!({"action":"killSwitch","state":"off"}),
    ] {
        let refused = ask("ax_orchestration", args.clone()).await;
        assert_eq!(refused["isError"], json!(true), "{args}: {refused}");
        assert!(
            refused.to_string().contains("Optional modules"),
            "{refused}"
        );
    }
    // Agents are policy agents: listing them answers whatever the module
    // state, and creates no orchestration table (SPEC-04 R8).
    let answer = ask("ax_orchestration", json!({"action":"agents"})).await;
    assert_eq!(answer["isError"], json!(false), "{answer}");
    assert_eq!(answer["structuredContent"]["agents"], json!([]), "{answer}");
    // Reading and stopping answer, with nothing stored.
    for args in [
        json!({"action":"runs"}),
        json!({"action":"overview"}),
        json!({"action":"killSwitch","state":"on"}),
    ] {
        let answer = ask("ax_orchestration", args.clone()).await;
        assert_eq!(answer["isError"], json!(false), "{args}: {answer}");
        assert_eq!(
            answer["structuredContent"]["empty"],
            json!(true),
            "{answer}"
        );
    }
    let database = dir.path().join("alpha").join(".ax").join("ax.db");
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", database.display()))
        .await
        .unwrap();
    let tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name LIKE 'orch_%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(tables, 0, "an off module creates no orchestration table");

    // Back on: the same project starts work again.
    ask(
        "ax_settings",
        json!({"action":"set","values":{"orchestration.project.enabled":true}}),
    )
    .await;
    let installed = ask(
        "ax_orchestration",
        json!({"action":"templateInstall","id":"code-reviewer"}),
    )
    .await;
    assert_eq!(installed["isError"], json!(false), "{installed}");
}

/// alpha and beta behind a server that runs the built-in sign-in.
async fn sign_in_fixture() -> (tempfile::TempDir, Router, ax_mcp::remote::oauth::OAuthStore) {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let store = ax_mcp::remote::oauth::OAuthStore::with_pool(pool, "https://ax.example")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO remote_oauth_clients VALUES ('https://ax.example','c1','Laptop IDE','[]',0,0)",
    )
    .execute(&store.pool)
    .await
    .unwrap();
    for (id, project) in [("req-alpha", "alpha"), ("req-beta", "beta")] {
        sqlx::query("INSERT INTO remote_oauth_requests(origin,id,nonce_hash,client_id,redirect,state,challenge,scope,project,resource,expires) VALUES ('https://ax.example',?,?,'c1','http://127.0.0.1:8765/callback','state-secret','challenge-secret','ax:context',?,'https://ax.example',?)")
            .bind(id)
            .bind(format!("nonce-{id}"))
            .bind(project)
            .bind(chrono_now() + 600)
            .execute(&store.pool)
            .await
            .unwrap();
    }
    isolate_usage_db();
    let dir = tempfile::tempdir().unwrap();
    let projects = vec![
        project(dir.path(), "alpha").await,
        project(dir.path(), "beta").await,
    ];
    let mut config = base_config(
        projects,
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
    )
    .with_oauth_store(store.clone());
    (dir, router(RemoteState::new(config, verifier)), store)
}

// A headless Ax has no Command Center to approve a browser sign-in in: the
// admin grant decides it through the remote server.
#[tokio::test]
async fn sign_ins_are_decided_by_the_admin_grant_where_the_built_in_sign_in_runs() {
    // Without the built-in sign-in the tool does not exist.
    let (_plain_dir, plain) = fixture().await;
    assert!(!tool_names(&plain, "alpha", ADMIN_KEY)
        .await
        .contains(&"ax_sign_ins".to_string()));
    let session = open(&plain, "alpha", ADMIN_KEY).await;
    let (status, body) = call(
        &plain,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_sign_ins",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (_dir, app, store) = sign_in_fixture().await;
    for (project, secret) in [
        ("alpha", CONTEXT_KEY),
        ("alpha", WRITE_KEY),
        ("beta", BETA_KEY),
    ] {
        assert!(!tool_names(&app, project, secret)
            .await
            .contains(&"ax_sign_ins".to_string()));
        let session = open(&app, project, secret).await;
        for arguments in [json!({}), json!({"action":"approve","id":"req-alpha"})] {
            let (status, body) =
                call(&app, project, secret, &session, "ax_sign_ins", arguments).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{}: {body}", grant(secret));
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }
    let waiting: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM remote_oauth_requests WHERE status='pending'")
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(waiting, 2, "a refused call decided nothing");

    assert!(tool_names(&app, "alpha", ADMIN_KEY)
        .await
        .contains(&"ax_sign_ins".to_string()));
    let session = open(&app, "alpha", ADMIN_KEY).await;
    let (status, body) = call(&app, "alpha", ADMIN_KEY, &session, "ax_sign_ins", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let list = structured(&body);
    assert_eq!(list["count"], json!(1), "{body}");
    assert_eq!(list["requests"][0]["id"], "req-alpha");
    assert_eq!(list["requests"][0]["status"], "pending");
    let whole = body.to_string();
    for hidden in ["req-beta", "nonce-", "state-secret", "challenge-secret"] {
        assert!(!whole.contains(hidden), "{hidden} in {whole}");
    }
    // The sign-in of another project cannot be decided from this connection.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_sign_ins",
        json!({"action":"approve","id":"req-beta"}),
    )
    .await;
    assert!(is_error(&body), "{body}");
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_sign_ins",
        json!({"action":"approve","id":"req-alpha","projectPath":"/tmp"}),
    )
    .await;
    assert_eq!(body["error"]["code"], json!(-32602), "{body}");

    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_sign_ins",
        json!({"action":"approve","id":"req-alpha"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(text(&body), "Sign-in approved");
    assert_eq!(structured(&body)["requests"][0]["status"], "approved");
    let states: Vec<(String, String)> =
        sqlx::query_as("SELECT id, status FROM remote_oauth_requests ORDER BY id")
            .fetch_all(&store.pool)
            .await
            .unwrap();
    assert_eq!(
        states,
        [
            ("req-alpha".to_string(), "approved".to_string()),
            ("req-beta".to_string(), "pending".to_string())
        ]
    );
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &session,
        "ax_sign_ins",
        json!({"action":"revoke","id":"req-alpha"}),
    )
    .await;
    assert_eq!(text(&body), "Sign-in revoked");

    let pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT event_type, subject_id, details FROM security_audit_log WHERE subject_type = 'sign_in' ORDER BY rowid")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| (r.0.as_str(), r.1.as_str()))
            .collect::<Vec<_>>(),
        [
            ("sign_in.approve", "req-alpha"),
            ("sign_in.revoke", "req-alpha")
        ]
    );
    for row in &rows {
        assert!(
            row.2.contains("key:adm") && row.2.contains("Laptop IDE"),
            "{}",
            row.2
        );
        assert!(!row.2.contains("secret"), "{}", row.2);
    }

    // It is described as an admin tool that changes something.
    let (_, _, list) = send(
        &app,
        "alpha",
        ADMIN_KEY,
        Some(&session),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let tool = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ax_sign_ins")
        .unwrap()
        .clone();
    assert_eq!(tool["annotations"]["readOnlyHint"], json!(false), "{tool}");
    assert!(
        tool["securitySchemes"][0]["scopes"]
            .as_array()
            .unwrap()
            .contains(&json!("ax:admin")),
        "{tool}"
    );
}

/// SPEC-1B B1, B2: reading agents is for every credential, as reading skills
/// is; changing them needs the admin grant, as changing rules does.
#[tokio::test]
async fn agents_need_the_admin_grant_to_change_and_not_to_read() {
    let (dir, app) = fixture().await;
    let save = json!({
        "action": "save",
        "kind": "agent",
        "item": {
            "frontmatter": {
                "name": "spec-validator",
                "description": "Validates implementation against specifications.",
                "tools": "Read, Grep, Glob",
                "model": "sonnet",
                "maxTurns": 30
            },
            "body": "You are a validator."
        }
    });

    // Without the admin grant: ax_agents is listed, ax_policy_manage is not, and a call is refused.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        let names = tool_names(&app, "alpha", secret).await;
        assert!(names.contains(&"ax_agents".to_owned()), "{}", grant(secret));
        assert!(
            !names.contains(&"ax_policy_manage".to_owned()),
            "{}",
            grant(secret)
        );
        let session = open(&app, "alpha", secret).await;
        let (_, refused) = call(
            &app,
            "alpha",
            secret,
            &session,
            "ax_policy_manage",
            save.clone(),
        )
        .await;
        assert!(is_error(&refused), "{refused}");
        let (status, listed) = call(&app, "alpha", secret, &session, "ax_agents", json!({})).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!is_error(&listed), "{listed}");
        assert_eq!(structured(&listed)["agents"], json!([]));
    }
    assert!(!dir
        .path()
        .join("alpha/.agents/agents/spec-validator.md")
        .exists());

    // With it: the save works and every credential reads the result.
    let admin = open(&app, "alpha", ADMIN_KEY).await;
    let (_, saved) = manage(&app, &admin, save).await;
    assert!(!is_error(&saved), "{saved}");
    assert_eq!(structured(&saved)["kind"], "agent");
    assert!(
        text(&saved).contains("agent spec-validator created"),
        "{saved}"
    );
    assert!(dir
        .path()
        .join("alpha/.agents/agents/spec-validator.md")
        .is_file());

    let reader = open(&app, "alpha", CONTEXT_KEY).await;
    let (_, listed) = call(&app, "alpha", CONTEXT_KEY, &reader, "ax_agents", json!({})).await;
    let agents = structured(&listed)["agents"].as_array().cloned().unwrap();
    assert_eq!(agents.len(), 1, "{listed}");
    assert_eq!(agents[0]["name"], "spec-validator");
    assert!(agents[0].get("body").is_none(), "no bodies in the list");
    let (_, one) = call(
        &app,
        "alpha",
        CONTEXT_KEY,
        &reader,
        "ax_agents",
        json!({ "name": "spec-validator" }),
    )
    .await;
    assert_eq!(structured(&one)["body"], "You are a validator.");

    // Another project never sees it.
    let other = open(&app, "beta", BETA_KEY).await;
    let (_, beta) = call(&app, "beta", BETA_KEY, &other, "ax_agents", json!({})).await;
    assert_eq!(structured(&beta)["agents"], json!([]));

    // The other write actions are refused without the grant, too.
    for arguments in [
        json!({"action":"set_enabled","kind":"agent","id":"spec-validator","enabled":false}),
        json!({"action":"delete","kind":"agent","id":"spec-validator"}),
        json!({"action":"import","kind":"agent","id":"spec-validator"}),
    ] {
        let (_, refused) = call(
            &app,
            "alpha",
            WRITE_KEY,
            &reader,
            "ax_policy_manage",
            arguments.clone(),
        )
        .await;
        assert!(is_error(&refused), "{arguments}");
    }
    let (_, deleted) = manage(
        &app,
        &admin,
        json!({"action":"delete","kind":"agent","id":"spec-validator"}),
    )
    .await;
    assert!(!is_error(&deleted), "{deleted}");
}

/// Review 08-6 (SPEC-05 X15, SPEC-08 scenario 10): remotely,
/// `ax_policy_manage` needs the project admin grant (a credential without it
/// is refused before the tool runs, see `e2_…`), and a grant change made with
/// it is audited as that credential, not as "policy".
// It reads the orchestration audit tables: only with that module built.
#[cfg(feature = "orchestration")]
#[tokio::test]
async fn a_remote_grant_change_through_policy_manage_is_the_credentials() {
    let (dir, app) = fixture().await;
    let admin = open(&app, "alpha", ADMIN_KEY).await;
    // The orchestration tables exist, so a grant change is audited.
    let pool = sqlx::SqlitePool::connect(&format!(
        "sqlite:{}",
        dir.path().join("alpha/.ax/ax.db").display()
    ))
    .await
    .unwrap();
    ax_orchestrator::ensure_schema(&pool).await.unwrap();
    let save = |grants: Value| {
        json!({"action":"save","kind":"agent","item":{
            "frontmatter":{"name":"granted","description":"An agent","grants":grants},
            "body":"Do the work."}})
    };
    // The admin grant is an operator: it may add the grant, as itself.
    let (_, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &admin,
        "ax_policy_manage",
        save(json!({"network":"unenforced-accepted"})),
    )
    .await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let actors: Vec<String> = sqlx::query_scalar(
        "SELECT actor FROM orch_audit WHERE action = 'agent.grants' ORDER BY rowid",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(actors.len(), 1, "{actors:?}");
    assert!(
        actors[0] != "policy" && actors[0].contains("adm"),
        "{actors:?}"
    );
}

/// Opens a session that names its client, as ax-admin names itself.
async fn open_as(app: &Router, project: &str, secret: &str, client: &str) -> String {
    let (status, session, _) = send(
        app,
        project,
        secret,
        None,
        common::initialize_request(client),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    session.expect("session id")
}

/// What a project's activity stores hold for one tool: MCP call rows in
/// usage.db, session events in usage.db, and lines of the project's verbose
/// log that name it.
async fn activity(root: &std::path::Path, tool: &str) -> (i64, i64, usize) {
    let usage = common::isolate_process().join("usage.db");
    let pool = sqlx::SqlitePool::connect(&format!("sqlite:{}", usage.display()))
        .await
        .unwrap();
    let scope = root.canonicalize().unwrap().to_string_lossy().into_owned();
    let calls: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mcp_call_log WHERE tool = ?1 AND (project = ?2 OR project = ?3)",
    )
    .bind(tool)
    .bind(root.display().to_string())
    .bind(&scope)
    .fetch_one(&pool)
    .await
    .unwrap_or(0);
    let events: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mcp_session_index WHERE tool = ?1 AND project = ?2",
    )
    .bind(tool)
    .bind(&scope)
    .fetch_one(&pool)
    .await
    .unwrap_or(0);
    pool.close().await;
    let mut lines = 0;
    if let Ok(entries) = std::fs::read_dir(root.join(".ax")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.contains("verbose") || name.ends_with(".log") {
                let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
                lines += text.lines().filter(|line| line.contains(tool)).count();
            }
        }
    }
    (calls, events, lines)
}

/// SPEC-11 U7, Q11-11, scenario 11: read calls of ax-admin made with the
/// admin key write no MCP call row to usage.db, no session event and nothing
/// to the project's verbose log; the same reads from another client with the
/// same key are recorded as before. Each store is checked.
#[tokio::test]
async fn ax_admin_reads_with_the_admin_key_leave_no_project_activity() {
    let (dir, app) = fixture().await;
    let root = dir.path().join("alpha");
    let admin = open_as(&app, "alpha", ADMIN_KEY, "ax-admin").await;
    for (tool, arguments) in [
        ("ax_search", json!({"query": "remote_fixture"})),
        ("ax_cache_status", json!({})),
        ("ax_logs", json!({})),
    ] {
        let (status, body) = call(&app, "alpha", ADMIN_KEY, &admin, tool, arguments).await;
        assert_eq!(status, StatusCode::OK, "{tool}: {body}");
        assert_ne!(body["result"]["isError"], json!(true), "{tool}: {body}");
    }
    // ax_orchestration is answered before the engine: it records no call either.
    #[cfg(feature = "orchestration")]
    {
        let (status, body) = call(
            &app,
            "alpha",
            ADMIN_KEY,
            &admin,
            "ax_orchestration",
            json!({"action": "module"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    // The same key from another client: recorded, which also shows the
    // stores are written in this test.
    let other = open_as(&app, "alpha", ADMIN_KEY, "admin-test").await;
    call(&app, "alpha", ADMIN_KEY, &other, "ax_cycles", json!({})).await;
    let deadline = std::time::Instant::now() + WAIT_DEADLINE;
    loop {
        let (calls, events, lines) = activity(&root, "ax_cycles").await;
        if calls >= 1 && events >= 1 && lines >= 1 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the other client's call was not recorded: {calls} calls, {events} events, {lines} log lines"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The background writers of the earlier calls had their chance first.
    tokio::time::sleep(Duration::from_millis(500)).await;
    for tool in [
        "ax_search",
        "ax_cache_status",
        "ax_logs",
        "ax_orchestration",
    ] {
        assert_eq!(activity(&root, tool).await, (0, 0, 0), "{tool}");
    }
    // A change is not a read: ax-admin's sync is still recorded.
    let (status, body) = call(&app, "alpha", ADMIN_KEY, &admin, "ax_sync", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let deadline = std::time::Instant::now() + WAIT_DEADLINE;
    while activity(&root, "ax_sync").await.0 < 1 {
        assert!(
            std::time::Instant::now() < deadline,
            "ax-admin's sync was not recorded"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// docs/specs/global-policy-managers/SPEC.md, part B: everybody reads the
/// global rules and skills; an owner or an appointed manager changes them;
/// only an owner appoints.
#[tokio::test]
async fn global_policy_is_read_by_all_and_changed_by_owners_and_appointed_managers() {
    use ax_global_db::access;
    let (_dir, app) = fixture().await;
    let db = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let structured = |body: &Value| body["result"]["structuredContent"].clone();
    let rule = |id: &str, body: &str| {
        json!({"action":"save","kind":"rule","expected_version":0,
               "item":{"frontmatter":{"id":id,"level":"INFO","alwaysApply":true},"body":body}})
    };
    const DENIED: &str = "Only an owner or a global policy manager that an owner appointed can change global rules and skills";

    // The admin grant has an owner's rights: it creates a rule for the whole machine.
    let admin = open(&app, "alpha", ADMIN_KEY).await;
    let (status, body) = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &admin,
        "ax_global_policy",
        rule("gp-e2e-rule", "Say juniper."),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(structured(&body)["change"], json!("created"), "{body}");
    let version = structured(&body)["version"].as_i64().unwrap();

    // A context or write key is not offered the tool and cannot call it.
    for secret in [CONTEXT_KEY, WRITE_KEY] {
        assert!(!tool_names(&app, "alpha", secret)
            .await
            .contains(&"ax_global_policy".to_string()));
        let session = open(&app, "alpha", secret).await;
        for arguments in [
            json!({}),
            json!({"action":"list"}),
            rule("gp-e2e-other", "No."),
            json!({"action":"delete","kind":"rule","id":"gp-e2e-rule"}),
            json!({"action":"managers.grant","member_id":"ann"}),
        ] {
            let (status, body) = call(
                &app,
                "alpha",
                secret,
                &session,
                "ax_global_policy",
                arguments,
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert_eq!(body["error"], "Tool is unavailable remotely");
        }
    }
    let body = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &admin,
        "ax_global_policy",
        json!({"action":"list","kind":"rule"}),
    )
    .await
    .1;
    let ids: Vec<Value> = structured(&body)["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].clone())
        .collect();
    assert!(ids.contains(&json!("gp-e2e-rule")), "{body}");
    assert!(!ids.contains(&json!("gp-e2e-other")), "{body}");

    // A member's token cannot carry the scope before an owner appoints the member.
    // "ann" is a subject of alpha, so her tokens connect.
    let _ = access::create_member(&db, "ann", "Ann", None, access::MemberRole::Admin).await;
    // With another admin scope she is offered the tool, reads, and cannot change or appoint.
    let team = vec!["context:read".to_string(), "admin:team".to_string()];
    access::create_client(&db, "gp-team", "ann", "Ann's team CLI", "cli", &team)
        .await
        .unwrap();
    let reader = access::issue_client_credential(&db, "gp-team", None)
        .await
        .unwrap()
        .token;
    assert!(tool_names(&app, "alpha", &reader)
        .await
        .contains(&"ax_global_policy".to_string()));
    let reader_session = open(&app, "alpha", &reader).await;
    let as_reader = |arguments: Value| {
        let (app, session, token) = (app.clone(), reader_session.clone(), reader.clone());
        async move {
            call(
                &app,
                "alpha",
                &token,
                &session,
                "ax_global_policy",
                arguments,
            )
            .await
            .1
        }
    };
    let body = as_reader(json!({})).await;
    assert_eq!(
        structured(&body)["can"],
        json!({"read":true,"manage":false,"appoint":false}),
        "{body}"
    );
    let body = as_reader(json!({"action":"get","kind":"rule","id":"gp-e2e-rule"})).await;
    assert_eq!(structured(&body)["item"]["body"], json!("Say juniper."));
    for arguments in [
        rule("gp-e2e-other", "No."),
        json!({"action":"delete","kind":"rule","id":"gp-e2e-rule"}),
    ] {
        let body = as_reader(arguments).await;
        assert_eq!(body["result"]["isError"], json!(true), "{body}");
        assert_eq!(text(&body), DENIED);
    }
    let body = as_reader(json!({"action":"managers.grant","member_id":"ann"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    assert_eq!(
        text(&body),
        "Only an owner can appoint or revoke a global policy manager"
    );
    let scopes = vec![
        "context:read".to_string(),
        "admin:global-policy".to_string(),
    ];
    assert!(
        access::create_client(&db, "gp-early", "ann", "Early", "cli", &scopes)
            .await
            .is_err()
    );
    let body = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &admin,
        "ax_global_policy",
        json!({"action":"managers.grant","member_id":"ann"}),
    )
    .await
    .1;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(
        structured(&body)["managers"][0]["memberId"],
        json!("ann"),
        "{body}"
    );
    // The team list says who is appointed, so ax-admin can offer the scope for her clients.
    let body = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &admin,
        "ax_access",
        json!({"action":"members.list"}),
    )
    .await
    .1;
    let appointed: Vec<Value> = structured(&body)["members"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["global_policy_manager"] == json!(true))
        .map(|m| m["id"].clone())
        .collect();
    assert_eq!(appointed, [json!("ann")], "{body}");
    access::create_client(&db, "gp-cli", "ann", "Ann's CLI", "cli", &scopes)
        .await
        .unwrap();
    let token = access::issue_client_credential(&db, "gp-cli", None)
        .await
        .unwrap()
        .token;

    // The appointed manager changes the rule on the version that was read.
    let session = open(&app, "alpha", &token).await;
    let as_manager = |arguments: Value| {
        let (app, session, token) = (app.clone(), session.clone(), token.clone());
        async move {
            call(
                &app,
                "alpha",
                &token,
                &session,
                "ax_global_policy",
                arguments,
            )
            .await
            .1
        }
    };
    let body = as_manager(json!({})).await;
    assert_eq!(
        structured(&body)["can"],
        json!({"read":true,"manage":true,"appoint":false}),
        "{body}"
    );
    let mut edit = rule("gp-e2e-rule", "Say cedar.");
    edit["expected_version"] = json!(version + 7);
    let body = as_manager(edit.clone()).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");
    assert!(text(&body).contains("changed since it was read"), "{body}");
    edit["expected_version"] = json!(version);
    let body = as_manager(edit).await;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    assert_eq!(structured(&body)["change"], json!("updated"), "{body}");
    // A manager is no owner.
    let body = as_manager(json!({"action":"managers.revoke","member_id":"ann"})).await;
    assert_eq!(body["result"]["isError"], json!(true), "{body}");

    // Revoking takes the capability from the token that is in use.
    let body = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &admin,
        "ax_global_policy",
        json!({"action":"managers.revoke","member_id":"ann"}),
    )
    .await
    .1;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    // That token carried nothing else, so the tool is gone for it; her other
    // token still reads, and the rule is as the manager left it.
    let (status, body) = call(
        &app,
        "alpha",
        &token,
        &session,
        "ax_global_policy",
        rule("gp-e2e-rule", "Say walnut."),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(!tool_names(&app, "alpha", &token)
        .await
        .contains(&"ax_global_policy".to_string()));
    let body = as_reader(rule("gp-e2e-rule", "Say walnut.")).await;
    assert_eq!(text(&body), DENIED);
    let body = as_reader(json!({"action":"get","kind":"rule","id":"gp-e2e-rule"})).await;
    assert_eq!(structured(&body)["item"]["body"], json!("Say cedar."));

    // The owner removes it; the trail names who did what.
    let body = call(
        &app,
        "alpha",
        ADMIN_KEY,
        &admin,
        "ax_global_policy",
        json!({"action":"delete","kind":"rule","id":"gp-e2e-rule"}),
    )
    .await
    .1;
    assert_eq!(body["result"]["isError"], json!(false), "{body}");
    let events: Vec<(String, String)> = sqlx::query_as(
        "SELECT event_type, details FROM security_audit_log
         WHERE subject_id IN ('gp-e2e-rule', 'ann') AND event_type LIKE 'global_policy.%'
         ORDER BY id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    let names: Vec<&str> = events.iter().map(|(event, _)| event.as_str()).collect();
    assert_eq!(
        names,
        [
            "global_policy.rule_saved",
            "global_policy.manager_granted",
            "global_policy.rule_saved",
            "global_policy.manager_revoked",
            "global_policy.rule_deleted"
        ]
    );
    assert!(events[0].1.contains("key:adm"), "{}", events[0].1);
    assert!(events[2].1.contains("client:gp-cli"), "{}", events[2].1);
}

//! P13-R09 (AX-SPEC-INTELLIGENCE-001 P13.G, P13-AC03, plan decision 5): the
//! admin log (`ax_admin` `log`) shows the AX administrative actions of one
//! project and nothing else.
//!
//! - Per project: the rows of one project never appear for another.
//! - Apart from the call log: an operational call (`ax_search`) is in
//!   `ax_logs` and not in the admin log; an admin row is never in `ax_logs`,
//!   and `ax_admin` itself writes no call row.
//! - Apart from operational audit rows: refusals of other admin tools
//!   (`plugin.denied`, `server.denied`) name the project too, but stay out.
//! - A refused admin call leaves a `denied` row.
//!
//! Each test uses project ids of its own: the global database of this
//! process is shared by its tests.
mod common;

use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{ApiKey, RemoteConfig},
    server::{router, RemoteState},
};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

/// The events of the admin log: `<subject>.<action>` of these subjects.
const ADMIN_SUBJECTS: [&str; 5] = ["settings", "seeding", "learned_memory", "admin", "answer"];
const WAIT_DEADLINE: Duration = Duration::from_secs(120);

fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let base = common::isolate_process();
    ONCE.call_once(|| {
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
    });
}

fn admin_key(project: &str) -> String {
    format!("{project}-p13-log-admin-key")
}

fn context_key(project: &str) -> String {
    format!("{project}-p13-log-context-key")
}

/// One indexed project per id, each with an admin and a context key.
async fn fixture(ids: &[&str]) -> (tempfile::TempDir, Router) {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let mut projects = Vec::new();
    let mut keys: Vec<ApiKey> = Vec::new();
    for id in ids {
        projects.push(common::indexed_project(dir.path(), id).await);
        keys.push(common::api_key(
            &format!("{id}-adm"),
            &admin_key(id),
            id,
            true,
            true,
        ));
        keys.push(common::api_key(
            &format!("{id}-ctx"),
            &context_key(id),
            id,
            false,
            false,
        ));
    }
    let mut config: RemoteConfig = common::remote_config(projects, keys);
    config.validate().unwrap();
    let config = Arc::new(config);
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        common::signing().jwks.clone(),
        reqwest::Client::new(),
    );
    (dir, router(RemoteState::new(config, verifier)))
}

/// One `tools/call` on `project` over remote MCP in a fresh session.
async fn call(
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
        common::initialize_request("p13-log-test"),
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

/// A successful tool reply; its `structuredContent`.
fn answer(what: &str, status: StatusCode, body: &Value) -> Value {
    assert_eq!(status, StatusCode::OK, "{what}: {body}");
    assert_ne!(body["result"]["isError"], json!(true), "{what}: {body}");
    body["result"]["structuredContent"].clone()
}

/// Every admin-log row of `project`, read with its admin key.
async fn admin_log(app: &Router, project: &str) -> Vec<Value> {
    let (status, body) = call(
        app,
        project,
        &admin_key(project),
        "ax_admin",
        json!({"action": "log", "limit": 200}),
    )
    .await;
    let log = answer("ax_admin log", status, &body);
    assert_eq!(log["project"], project, "{log}");
    assert_eq!(log["next"], Value::Null, "one page holds them: {log}");
    log["rows"].as_array().cloned().unwrap_or_default()
}

fn events(rows: &[Value]) -> BTreeSet<String> {
    rows.iter()
        .filter_map(|row| row["event"].as_str().map(str::to_owned))
        .collect()
}

/// Whether an event is one of the admin log's own (`<subject>.` of
/// [`ADMIN_SUBJECTS`]).
fn is_admin_event(event: &str) -> bool {
    ADMIN_SUBJECTS
        .iter()
        .any(|subject| event.starts_with(&format!("{subject}.")))
}

#[tokio::test]
async fn admin_rows_of_one_project_never_appear_for_another() {
    let (_dir, app) = fixture(&["alpha", "beta"]).await;
    let (status, body) = call(
        &app,
        "alpha",
        &admin_key("alpha"),
        "ax_settings",
        json!({"action": "set", "values": {"ship.target_branch": "develop"}}),
    )
    .await;
    answer("alpha set", status, &body);
    let (status, body) = call(
        &app,
        "beta",
        &admin_key("beta"),
        "ax_settings",
        json!({"action": "set", "values": {"reviews.commentLanguage": "nl"}}),
    )
    .await;
    answer("beta set", status, &body);
    // Two refused admin calls on alpha: a settings change and the log itself.
    let (status, _) = call(
        &app,
        "alpha",
        &context_key("alpha"),
        "ax_settings",
        json!({"action": "set", "values": {"ship.target_branch": "hacked"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = call(
        &app,
        "alpha",
        &context_key("alpha"),
        "ax_admin",
        json!({"action": "log"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "Tool is unavailable remotely");

    let alpha = admin_log(&app, "alpha").await;
    let beta = admin_log(&app, "beta").await;
    for (project, rows) in [("alpha", &alpha), ("beta", &beta)] {
        assert!(!rows.is_empty(), "{project}");
        for row in rows.iter() {
            assert_eq!(row["details"]["project"], project, "{row}");
            assert_eq!(row["subject"], project, "{row}");
        }
    }
    let alpha_events = events(&alpha);
    for event in ["settings.set", "settings.denied", "admin.denied"] {
        assert!(alpha_events.contains(event), "{event}: {alpha_events:?}");
    }
    assert_eq!(events(&beta), BTreeSet::from(["settings.set".to_owned()]));
    let keys = |rows: &[Value]| -> Vec<Value> {
        rows.iter()
            .filter(|row| row["event"] == "settings.set")
            .map(|row| row["details"]["keys"].clone())
            .collect()
    };
    assert_eq!(keys(&alpha), [json!(["ship.target_branch"])]);
    assert_eq!(keys(&beta), [json!(["reviews.commentLanguage"])]);
    let alpha_ids: BTreeSet<i64> = alpha.iter().filter_map(|r| r["id"].as_i64()).collect();
    assert!(beta
        .iter()
        .filter_map(|r| r["id"].as_i64())
        .all(|id| !alpha_ids.contains(&id)));
    // Newest first.
    let ids: Vec<i64> = alpha.iter().filter_map(|r| r["id"].as_i64()).collect();
    assert!(ids.windows(2).all(|w| w[0] > w[1]), "{ids:?}");

    // beta's admin key holds no grant on alpha: no way into alpha's log,
    // over remote MCP or REST. Over MCP the key is refused at `initialize`
    // already (no grant on the project), so no session reaches a tool call.
    let (status, headers, body) = common::post(
        &app,
        "alpha",
        Some(&admin_key("beta")),
        None,
        common::initialize_request("p13-log-test"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(headers.get("mcp-session-id").is_none(), "{body}");
    assert!(!body.to_string().contains("ship.target_branch"), "{body}");
    let request = Request::get("/v1/projects/alpha/tools/ax_admin?action=log")
        .header("authorization", format!("Bearer {}", admin_key("beta")))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("ship.target_branch"));
}

/// The rows of `event_type` in the security audit table that name
/// `project`, read without ax.
async fn audit_rows(project: &str, event_type: &str) -> i64 {
    let path = common::isolate_process().join("global.db");
    let pool = sqlx::SqlitePool::connect(&format!("sqlite:{}", path.display()))
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM security_audit_log
         WHERE event_type = ?1 AND json_extract(details, '$.project') = ?2",
    )
    .bind(event_type)
    .bind(project)
    .fetch_one(&pool)
    .await
    .unwrap_or(0);
    pool.close().await;
    count
}

#[tokio::test]
async fn the_admin_log_holds_admin_actions_and_no_operational_rows() {
    let (_dir, app) = fixture(&["gamma"]).await;
    let admin = admin_key("gamma");
    // The admin log is read before the operational call, so its call (if
    // it wrote one) would be recorded before the one waited for below.
    admin_log(&app, "gamma").await;
    let (status, body) = call(
        &app,
        "gamma",
        &admin,
        "ax_settings",
        json!({"action": "set", "values": {"ship.target_branch": "develop"}}),
    )
    .await;
    answer("set", status, &body);
    let (status, body) = call(
        &app,
        "gamma",
        &admin,
        "ax_search",
        json!({"query": "remote_fixture"}),
    )
    .await;
    answer("search", status, &body);
    // Refusals of other admin tools are operational audit rows that name
    // the project as well (the Access and server views own them).
    for tool in ["ax_plugins", "ax_server"] {
        let (status, _) = call(&app, "gamma", &context_key("gamma"), tool, json!({})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{tool}");
    }
    assert!(audit_rows("gamma", "plugin.denied").await >= 1);
    assert!(audit_rows("gamma", "server.denied").await >= 1);

    // The call log: the operational call, written in the background.
    let deadline = std::time::Instant::now() + WAIT_DEADLINE;
    let entries = loop {
        let (status, body) = call(&app, "gamma", &admin, "ax_logs", json!({})).await;
        let entries = answer("ax_logs", status, &body)["entries"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if entries.iter().any(|e| e["tool"] == "ax_search") {
            break entries;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "ax_search was not recorded"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    for entry in &entries {
        // A call row: a tool and numbers, never an audit event.
        assert!(entry["tool"].is_string(), "{entry}");
        assert_ne!(entry["tool"], "ax_admin", "{entry}");
        for field in ["event", "subjectType", "details"] {
            assert!(entry.get(field).is_none(), "{field}: {entry}");
        }
    }

    // The admin log: the settings change, and none of the operational rows.
    let rows = admin_log(&app, "gamma").await;
    let seen = events(&rows);
    assert!(seen.contains("settings.set"), "{seen:?}");
    for event in &seen {
        assert!(is_admin_event(event), "{event} is not an admin action");
    }
    for row in &rows {
        assert!(
            ADMIN_SUBJECTS.contains(&row["subjectType"].as_str().unwrap_or("")),
            "{row}"
        );
        assert!(row.get("tool").is_none(), "{row}");
        assert!(!row.to_string().contains("ax_search"), "{row}");
    }
    assert!(!seen.contains("plugin.denied") && !seen.contains("server.denied"));
    // A filter on an operational subject finds nothing either.
    let (status, body) = call(
        &app,
        "gamma",
        &admin,
        "ax_admin",
        json!({"action": "log", "subjectType": "plugin"}),
    )
    .await;
    assert_eq!(answer("filtered", status, &body)["rows"], json!([]));
}

/// OD-40 (MRG-F02): `ax_answer` `backend` over remote MCP is an admin
/// action. The admin grant's change leaves an `answer.backend` row with the
/// backend name only; a context credential is refused and leaves an
/// `answer.denied` row. A read action (`jobs`) leaves no admin row.
#[tokio::test]
async fn answer_backend_is_an_admin_log_action() {
    let (_dir, app) = fixture(&["delta"]).await;
    // The local model: no vendor CLI runs, and the choice is written in this
    // process's isolated home.
    let choose = json!({"action": "backend", "backend": "local"});
    let (status, body) = call(
        &app,
        "delta",
        &admin_key("delta"),
        "ax_answer",
        choose.clone(),
    )
    .await;
    answer("admin backend", status, &body);
    let (status, body) = call(&app, "delta", &context_key("delta"), "ax_answer", choose).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "Tool is unavailable remotely");
    let (status, body) = call(
        &app,
        "delta",
        &context_key("delta"),
        "ax_answer",
        json!({"action": "jobs"}),
    )
    .await;
    answer("reader jobs", status, &body);

    let rows = admin_log(&app, "delta").await;
    let seen = events(&rows);
    for event in ["answer.backend", "answer.denied"] {
        assert!(seen.contains(event), "{event}: {seen:?}");
    }
    for row in rows.iter().filter(|row| row["subjectType"] == "answer") {
        let action = row["details"]["action"].as_str().unwrap_or("");
        assert_eq!(action, "backend", "{row}");
        assert!(!row.to_string().contains("jobs"), "{row}");
    }
    let changed: Vec<&Value> = rows
        .iter()
        .filter(|row| row["event"] == "answer.backend")
        .collect();
    assert_eq!(changed.len(), 1, "{rows:?}");
    assert_eq!(changed[0]["details"]["backend"], "local", "{}", changed[0]);
}

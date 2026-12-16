//! The shared-servers API of ax-admin: pulled team policy is served from the
//! cache (offline too), and every change needs the page's request token.
use ax_admin::{
    login::BrowserLogin,
    secrets::MemoryStore,
    server::{router, App, CSRF_HEADER},
    shared_servers::{Cache, CachedItem},
};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PORT: u16 = 7080;

fn app(dir: &std::path::Path) -> Arc<App> {
    App::new(
        dir.join("admin"),
        Arc::new(MemoryStore::default()),
        Arc::new(BrowserLogin),
        PORT,
    )
    .unwrap()
}

async fn call(
    app: &Arc<App>,
    method: &str,
    path: &str,
    body: Option<Value>,
    csrf: Option<&str>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", format!("127.0.0.1:{PORT}"));
    if let Some(token) = csrf {
        req = req.header(CSRF_HEADER, token);
    }
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = router(app.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn shared_servers_need_the_token_and_serve_the_cache_offline() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let (_, list) = call(&app, "GET", "/api/connections", None, None).await;
    let csrf = list["csrf"].as_str().unwrap().to_owned();

    let (status, body) = call(&app, "GET", "/api/shared-servers", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["servers"], json!([]));
    assert_eq!(body["everyMinutes"], 15);

    let id = "6f1c2d1e-aaaa-bbbb-cccc-000000000001";
    let path = format!("/api/shared-servers/{id}");
    let (status, _) = call(&app, "PUT", &path, Some(json!({"enabled": true})), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "no token, no change");
    let (status, _) = call(
        &app,
        "PUT",
        &path,
        Some(json!({"enabled": true})),
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "only a saved connection");
    let (status, _) = call(&app, "POST", &format!("{path}/sync"), None, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A pull that worked earlier keeps serving while the server is away.
    app.shared_servers.set_enabled(id, true).unwrap();
    app.shared_servers
        .save_cache(&Cache {
            connection_id: id.into(),
            name: "Team ax".into(),
            url: "http://127.0.0.1:1/projects/team/mcp".into(),
            project: None,
            synced_at: Some(1),
            tried_at: Some(2),
            error: Some("connection refused".into()),
            items: vec![CachedItem {
                kind: "skill".into(),
                id: "deploy".into(),
                text: "---\nname: deploy\ndescription: d\n---\nx\n".into(),
                path: None,
            }],
        })
        .unwrap();
    let (status, body) = call(&app, "GET", "/api/shared-servers/items", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"][0]["id"], "deploy");
    assert_eq!(body["items"][0]["sourceName"], "Team ax");
    assert_eq!(body["items"][0]["syncedAt"], 1);
}

#[tokio::test]
async fn global_locations_need_the_token_and_refuse_option_like_input() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let (_, list) = call(&app, "GET", "/api/connections", None, None).await;
    let csrf = list["csrf"].as_str().unwrap().to_owned();
    let input = json!({"location": "/nowhere"});
    let (status, _) = call(&app, "POST", "/api/shared-sources", Some(input), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &app,
        "POST",
        "/api/shared-sources",
        Some(json!({"location": "--help"})),
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "DELETE",
        "/api/shared-sources/--all",
        None,
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

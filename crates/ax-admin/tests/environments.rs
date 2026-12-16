//! The environments API of ax-admin: host detection, the saved list, and that
//! every change needs the page's request token.
use ax_admin::{
    login::BrowserLogin,
    secrets::MemoryStore,
    server::{router, App, CSRF_HEADER},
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
    let app = App::new(
        dir.join("admin"),
        Arc::new(MemoryStore::default()),
        Arc::new(BrowserLogin),
        PORT,
    )
    .unwrap();
    app.environments
        .set_file(dir.join("home").join(".ax").join("admin-environments.json"));
    app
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
async fn host_is_detected_on_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let (status, host) = call(&app, "GET", "/api/host", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(host["os"], std::env::consts::OS);
    assert_eq!(
        host["shell"],
        if cfg!(windows) { "powershell" } else { "posix" }
    );
    assert_eq!(
        host["axProgram"],
        if cfg!(windows) { "ax.exe" } else { "ax" }
    );
    assert_eq!(host["adminPort"], PORT);
}

#[tokio::test]
async fn environments_are_added_edited_and_removed_with_the_request_token() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let folder = dir.path().join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let (_, list) = call(&app, "GET", "/api/connections", None, None).await;
    let csrf = list["csrf"].as_str().unwrap().to_owned();
    let input = json!({"folder": folder, "port": 7291});

    // Without the token nothing changes.
    let (status, _) = call(&app, "POST", "/api/environments", Some(input.clone()), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, made) = call(
        &app,
        "POST",
        "/api/environments",
        Some(input.clone()),
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made}");
    let id = made["id"].as_str().unwrap().to_owned();

    // The same port twice, AX Admin's own port and a missing folder are refused.
    let (status, e) = call(&app, "POST", "/api/environments", Some(input), Some(&csrf)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(e["error"].as_str().unwrap().contains("already used"));
    let (status, _) = call(
        &app,
        "POST",
        "/api/environments",
        Some(json!({"folder": folder, "port": PORT})),
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "POST",
        "/api/environments",
        Some(json!({"folder": dir.path().join("nope"), "port": 7292})),
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, list) = call(&app, "GET", "/api/environments", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let row = &list["environments"][0];
    assert_eq!(row["name"], "project");
    assert_eq!(row["port"], 7291);
    assert_eq!(row["configExists"], false);
    assert_eq!(row["status"]["state"], "stopped");
    assert!(list["suggestedPort"].as_u64().is_some());

    // Starting a folder that has no configuration is refused with a reason.
    let (status, e) = call(
        &app,
        "POST",
        &format!("/api/environments/{id}/start"),
        Some(json!({})),
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["code"], "refused");
    // Stopping what does not run does nothing.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/environments/{id}/stop"),
        None,
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = call(
        &app,
        "PUT",
        &format!("/api/environments/{id}"),
        Some(json!({"folder": folder, "port": 7293, "name": "Renamed"})),
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, list) = call(&app, "GET", "/api/environments", None, None).await;
    assert_eq!(list["environments"][0]["name"], "Renamed");
    assert_eq!(list["environments"][0]["port"], 7293);

    let saved =
        std::fs::read_to_string(dir.path().join("home/.ax/admin-environments.json")).unwrap();
    assert!(saved.contains("Renamed"));

    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/api/environments/{id}"),
        None,
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/api/environments/{id}"),
        None,
        Some(&csrf),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The folder is untouched.
    assert!(folder.is_dir());
}

/// Init from AX Admin: the request token is required, an existing project is
/// refused without `rerun`, and nothing in it changes.
#[tokio::test]
async fn init_needs_the_token_and_refuses_an_existing_project() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let (_, list) = call(&app, "GET", "/api/connections", None, None).await;
    let csrf = list["csrf"].as_str().unwrap().to_owned();

    let (status, options) = call(&app, "GET", "/api/init", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(options["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p == "clean"));
    assert!(options["ides"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "claude"));

    let existing = dir.path().join("existing");
    std::fs::create_dir_all(existing.join(".ax")).unwrap();
    std::fs::write(existing.join(".ax").join("ax.db"), b"keep").unwrap();
    let input = json!({"folder": existing, "profile": "clean"});

    let (status, _) = call(&app, "POST", "/api/init", Some(input.clone()), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, e) = call(&app, "POST", "/api/init", Some(input), Some(&csrf)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["code"], "already_initialized");
    assert_eq!(
        std::fs::read(existing.join(".ax").join("ax.db")).unwrap(),
        b"keep"
    );

    for bad in [
        json!({"folder": "relative/path"}),
        json!({"folder": dir.path().join("missing")}),
        json!({"folder": "/"}),
        json!({"folder": dir.path(), "profile": "everything"}),
        json!({"folder": dir.path(), "ides": ["notepad"]}),
        json!({"folder": dir.path(), "servePort": 80}),
    ] {
        let (status, _) = call(&app, "POST", "/api/init", Some(bad.clone()), Some(&csrf)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (status, _) = call(&app, "GET", "/api/init/nope", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

//! The public address of ax-admin: refused until it is turned on, then only
//! for a browser that signed in with the access key, and never from another
//! origin. Loopback keeps working as before.
use ax_admin::{
    login::BrowserLogin,
    public,
    secrets::MemoryStore,
    server::{router, App, CSRF_HEADER},
};
use axum::{
    body::{to_bytes, Body},
    http::{header, Request, Response, StatusCode},
};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

const PORT: u16 = 7080;
const ORIGIN: &str = "https://admin.example.com";

fn app(home: &std::path::Path) -> Arc<App> {
    App::new(
        home.to_path_buf(),
        Arc::new(MemoryStore::default()),
        Arc::new(BrowserLogin),
        PORT,
    )
    .unwrap()
}

async fn send(app: &Arc<App>, request: Request<Body>) -> (StatusCode, Response<Body>) {
    let response = router(app.clone()).oneshot(request).await.unwrap();
    (response.status(), response)
}

async fn text(response: Response<Body>) -> String {
    String::from_utf8(
        to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

fn public_get(path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::builder()
        .uri(path)
        .header(header::HOST, "admin.example.com");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).unwrap()
}

fn sign_in(key: &str, origin: Option<&str>) -> Request<Body> {
    let mut request = Request::builder()
        .method("POST")
        .uri("/api/public/login")
        .header(header::HOST, "admin.example.com")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(origin) = origin {
        request = request.header(header::ORIGIN, origin);
    }
    request.body(Body::from(format!("key={key}"))).unwrap()
}

#[tokio::test]
async fn the_public_address_is_refused_until_it_is_turned_on() {
    let home = tempfile::tempdir().unwrap();
    let app = app(home.path());
    let (status, _) = send(&app, public_get("/api/connections", None)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_browser_signs_in_with_the_key_and_then_uses_the_api() {
    let home = tempfile::tempdir().unwrap();
    let enabled = public::enable(home.path(), ORIGIN).unwrap();
    let app = app(home.path());

    // Without a session: the page is the sign-in form, the API says sign in.
    let (status, response) = send(&app, public_get("/", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response.headers()[header::X_FRAME_OPTIONS], "DENY");
    assert!(text(response).await.contains("/api/public/login"));
    let (status, _) = send(&app, public_get("/api/connections", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A wrong key, and the right key from another origin, are refused.
    let (status, _) = send(&app, sign_in("nope", Some(ORIGIN))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = send(&app, sign_in(&enabled.key, Some("https://evil.example"))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&app, sign_in(&enabled.key, None)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The right key gives a secure session cookie.
    let (status, response) = send(&app, sign_in(&enabled.key, Some(ORIGIN))).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let set_cookie = response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(set_cookie.starts_with(public::COOKIE));
    assert!(set_cookie.contains("Secure") && set_cookie.contains("HttpOnly"));
    let cookie = set_cookie.split(';').next().unwrap().to_owned();

    let (status, response) = send(&app, public_get("/api/connections", Some(&cookie))).await;
    assert_eq!(status, StatusCode::OK);
    let body: Value = serde_json::from_str(&text(response).await).unwrap();
    let csrf = body["csrf"].as_str().unwrap().to_owned();

    // Changes still need the page's request token, and the public origin.
    let change = |origin: &str, token: Option<&str>| {
        let mut request = Request::builder()
            .method("POST")
            .uri("/api/connections/disconnect")
            .header(header::HOST, "admin.example.com")
            .header(header::COOKIE, cookie.as_str())
            .header(header::ORIGIN, origin);
        if let Some(token) = token {
            request = request.header(CSRF_HEADER, token);
        }
        request.body(Body::empty()).unwrap()
    };
    let (status, _) = send(&app, change(ORIGIN, None)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&app, change("https://evil.example", Some(&csrf))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(&app, change(ORIGIN, Some(&csrf))).await;
    assert!(
        status.is_success(),
        "a signed-in change was refused: {status}"
    );

    // Signing out ends the session.
    let logout = Request::builder()
        .method("POST")
        .uri("/api/public/logout")
        .header(header::HOST, "admin.example.com")
        .header(header::COOKIE, cookie.as_str())
        .header(header::ORIGIN, ORIGIN)
        .body(Body::empty())
        .unwrap();
    let (status, _) = send(&app, logout).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (status, _) = send(&app, public_get("/api/connections", Some(&cookie))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn loopback_is_unchanged_and_other_hosts_stay_refused() {
    let home = tempfile::tempdir().unwrap();
    public::enable(home.path(), ORIGIN).unwrap();
    let app = app(home.path());
    let loopback = Request::builder()
        .uri("/api/connections")
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .body(Body::empty())
        .unwrap();
    let (status, _) = send(&app, loopback).await;
    assert_eq!(status, StatusCode::OK);
    let other = Request::builder()
        .uri("/api/connections")
        .header(header::HOST, "other.example.com")
        .body(Body::empty())
        .unwrap();
    let (status, _) = send(&app, other).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

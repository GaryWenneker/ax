//! Read-only mode refuses every sign-in route that changes stored state:
//! recovery codes, sessions, passkeys and the avatar. Signing in itself stays
//! possible. `HOME` is process-global, so every scenario runs under one lock.

use std::net::SocketAddr;
use std::sync::{Mutex, MutexGuard};

use ax_web::WebHub;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use axum::Router;
use tower::ServiceExt;
use tower_http::cors::CorsLayer;

fn env_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

async fn app(home: &std::path::Path, readonly: bool) -> Router {
    std::env::set_var("HOME", home);
    std::env::set_var("AX_HOME_DIR", home);
    std::env::set_var("AX_NO_IDE_PANEL", "1");
    std::env::set_var("AX_GLOBAL_DB", home.join("global.db"));
    std::env::remove_var("AX_SHARE_TOKEN");
    let root = home.join("proj");
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    let pool = ax_global_db::open_and_init(&home.join("global.db"))
        .await
        .unwrap();
    ax_global_db::access::bootstrap_owner(&pool, "owner", "Owner", None)
        .await
        .unwrap();
    let hub = WebHub::open(root, readonly, 7070).await.unwrap();
    hub.nest_routers(CorsLayer::new())
}

async fn send(app: &Router, method: &str, uri: &str, body: &str) -> (StatusCode, String) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:7070")
        .header("origin", "http://127.0.0.1:7070")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// The sign-in routes that write: recovery codes, sessions, passkeys, avatar.
const WRITES: &[(&str, &str, &str)] = &[
    ("POST", "/api/web-auth/recovery/rotate", "{}"),
    ("DELETE", "/api/web-auth/sessions/some-session", ""),
    ("POST", "/api/web-auth/passkeys/registration/start", "{}"),
    (
        "POST",
        "/api/web-auth/passkeys/registration/finish",
        r#"{"ceremony":"x","credential":{}}"#,
    ),
    ("DELETE", "/api/web-auth/passkeys/some-key", ""),
    (
        "PATCH",
        "/api/web-auth/passkeys/some-key",
        r#"{"label":"x"}"#,
    ),
    ("POST", "/api/web-auth/avatar", r#"{"image":null}"#),
];

#[tokio::test]
#[allow(clippy::await_holding_lock)] // process-global env; the guard must cover the awaits
async fn read_only_mode_refuses_every_sign_in_write() {
    let _lock = env_lock();
    let home = tempfile::tempdir().unwrap();
    // Control: the local owner of a writable server rotates recovery codes.
    let writable = app(home.path(), false).await;
    let (status, codes) = send(&writable, "POST", "/api/web-auth/recovery/rotate", "{}").await;
    assert_eq!(status, StatusCode::OK, "{codes}");
    let readonly = app(home.path(), true).await;
    for (method, uri, body) in WRITES {
        let (status, text) = send(&readonly, method, uri, body).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{method} {uri} must be refused in read-only mode, got {status}: {text}"
        );
    }
}

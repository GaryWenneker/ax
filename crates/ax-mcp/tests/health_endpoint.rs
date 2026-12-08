//! SPEC-11 U5: HTTP `/health` reports the readiness of the orchestration
//! services the server hosts, from their own reports in memory, instead of
//! a constant. It stays unauthenticated and says nothing about a project.
#![cfg(feature = "orchestration")]
use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{OAuthConfig, Project, RemoteConfig},
    server::{router, RemoteState},
};
use ax_orchestrator::service::{ServiceOptions, Supervisor};
use ax_orchestrator::{ModuleStatus, Registry};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use jsonwebtoken::jwk::JwkSet;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

#[tokio::test]
async fn health_reports_the_hosted_services_without_naming_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("secret-project");
    std::fs::create_dir_all(&root).unwrap();
    let config = Arc::new(RemoteConfig {
        public_url: "https://ax.example.com".into(),
        oauth: OAuthConfig {
            built_in: false,
            issuer: "https://issuer.example.com/".into(),
            jwks_uri: "https://issuer.example.com/jwks".into(),
            clock_skew_seconds: ax_mcp::remote::config::DEFAULT_CLOCK_SKEW_SECONDS,
        },
        projects: vec![Project {
            id: "alpha".into(),
            root: root.clone(),
            subjects: vec![],
            write_subjects: vec![],
            admin_subjects: vec![],
        }],
        api_keys: vec![],
        allowed_origins: vec![],
        client_address_header: None,
    });
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        JwkSet { keys: vec![] },
        reqwest::Client::new(),
    );
    // One hosted service whose module is off: it stays stopped.
    let pool = |name: &str| {
        sqlx::sqlite::SqlitePoolOptions::new().connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true),
        )
    };
    let registry = Registry::new(
        pool("global.db").await.unwrap(),
        Some(pool("ax.db").await.unwrap()),
    )
    .with_module(Arc::new(ModuleStatus::off("agent orchestration is off")));
    let mut options = ServiceOptions::new(root.clone(), "remote-mcp");
    options.tick = Duration::from_millis(50);
    let supervisor = Supervisor::start(registry, options);
    let app = router(
        RemoteState::new(config, verifier).with_orchestration(vec![supervisor.health_handle()]),
    );
    // Wait for the supervisor's first pass.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let response = app
        .oneshot(Request::get("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1 << 16).await.unwrap()).unwrap();
    assert_eq!(body["ready"], json!(true), "{body}");
    assert_eq!(body["orchestration"]["stopped"], json!(1), "{body}");
    assert_eq!(body["orchestration"]["running"], json!(0), "{body}");
    assert_eq!(body["orchestration"]["ready"], json!(true), "{body}");
    let text = body.to_string();
    for secret in [
        "alpha",
        "secret-project",
        "remote-mcp",
        &dir.path().display().to_string(),
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    supervisor.stop().await;
}

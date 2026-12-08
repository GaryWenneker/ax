//! P13-R09 (AX-SPEC-INTELLIGENCE-001 P13.A, P13.C and P13.D; docs/specs/ax-admin):
//! the Learned memory pages of ax-admin against a real Ax remote MCP server.
//!
//! - Discovery (`ax_capabilities`) goes through the proxy for any project
//!   grant, although the server keeps it out of `tools/list` (P12 decision 5,
//!   P13 plan decision 3: the Components table reads `deferredSections`).
//! - Learned memory starts off; the admin connection sees its machine-wide
//!   switches read-only and its `ax_settings set` of them is refused (OD-36,
//!   P13-C02). The test then switches it on in the machine file, as `ax
//!   settings set` on the server would, and the reader connection is offered
//!   the read actions, while an admin action stays refused with the server's
//!   own message, passed through unchanged.
//!
//! The machine file (`<AX_HOME_DIR>/.ax/config.json`) is shared by the tests of
//! this binary: only one test writes it.
use ax_admin::{
    login::BrowserLogin,
    secrets::MemoryStore,
    server::{router, App, CSRF_HEADER},
};
use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{ApiKey, OAuthConfig, Project, RemoteConfig},
    server::{router as remote_router, RemoteState},
};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use jsonwebtoken::jwk::JwkSet;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::{Arc, Once, OnceLock},
};
use tower::ServiceExt;

const CONTEXT_KEY: &str = "p13-admin-context-secret-key";
const ADMIN_KEY: &str = "p13-admin-admin-secret-key";
const PORT: u16 = 7080;

const LAYER: &str = "memoryProviders.enabled";
const LEARNED: &str = "memoryProviders.providers.learned";

/// A temporary home, usage database and global database for this process.
/// `call_once` holds back every other test thread until they are set.
fn isolate() -> &'static PathBuf {
    static ONCE: Once = Once::new();
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    ONCE.call_once(|| {
        let base = tempfile::tempdir().unwrap().keep();
        let home = base.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("AX_HOME_DIR", &home);
        std::env::set_var("AX_USAGE_DB", base.join("usage.db"));
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
        std::env::remove_var("AX_MCP_TOOLS");
        BASE.set(base).unwrap();
    });
    BASE.get().unwrap()
}

/// The machine file the learned-memory gate reads in this process.
fn machine_config() -> Value {
    std::fs::read_to_string(isolate().join("home").join(".ax").join("config.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}))
}

fn key(id: &str, secret: &str, admin: bool) -> ApiKey {
    ApiKey {
        id: id.into(),
        sha256: hex::encode(Sha256::digest(secret.as_bytes())),
        projects: vec!["alpha".into()],
        write: admin,
        admin,
    }
}

/// A real Ax remote MCP server with one indexed project, on a loopback port.
struct Upstream {
    _dir: tempfile::TempDir,
    base: String,
}

impl Upstream {
    async fn start() -> Self {
        isolate();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("alpha");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("lib.rs"),
            "pub fn remote_fixture() -> u32 { 1 }\n",
        )
        .unwrap();
        let mut ax = ax_core::Ax::init(&root).await.unwrap();
        ax.index_all(
            ax_extraction::orchestrator::IndexOptions {
                quiet: true,
                ..Default::default()
            },
            None,
        )
        .await
        .unwrap();
        drop(ax);
        let mut config = RemoteConfig {
            public_url: "https://ax.example.com".into(),
            oauth: OAuthConfig {
                built_in: false,
                issuer: "https://issuer.example.com/".into(),
                jwks_uri: "https://issuer.example.com/jwks".into(),
                clock_skew_seconds: ax_mcp::remote::config::DEFAULT_CLOCK_SKEW_SECONDS,
            },
            projects: vec![Project {
                id: "alpha".into(),
                root,
                subjects: vec!["alpha".into()],
                write_subjects: vec!["alpha".into()],
                admin_subjects: vec![],
            }],
            api_keys: vec![key("ctx", CONTEXT_KEY, false), key("adm", ADMIN_KEY, true)],
            allowed_origins: vec![],
            client_address_header: None,
        };
        config.validate().unwrap();
        let config = Arc::new(config);
        let verifier = TokenVerifier::with_keys(
            config.clone(),
            JwkSet { keys: vec![] },
            reqwest::Client::new(),
        );
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = remote_router(RemoteState::new(config, verifier));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            _dir: dir,
            base: format!("http://127.0.0.1:{port}"),
        }
    }

    fn url(&self) -> String {
        format!("{}/projects/alpha/mcp", self.base)
    }
}

/// One ax-admin instance with one saved connection, the active one.
struct Admin {
    _home: tempfile::TempDir,
    router: Router,
    csrf: String,
}

impl Admin {
    async fn connect(upstream: &Upstream, name: &str, secret: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let app = App::new(
            home.path().join("ax-admin-home"),
            Arc::new(MemoryStore::default()),
            Arc::new(BrowserLogin),
            PORT,
        )
        .unwrap();
        let mut admin = Self {
            _home: home,
            router: router(app),
            csrf: String::new(),
        };
        let (status, body) = admin.get("/api/connections").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        admin.csrf = body["csrf"].as_str().unwrap().to_owned();
        let (status, body) = admin
            .post(
                "/api/connections",
                json!({"name": name, "url": upstream.url(), "auth": {"type": "api_key", "key": secret}}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        admin
    }

    async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 16 * 1024 * 1024)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.send(
            Request::get(path)
                .header("host", format!("127.0.0.1:{PORT}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.send(
            Request::post(path)
                .header("host", format!("127.0.0.1:{PORT}"))
                .header("content-type", "application/json")
                .header(CSRF_HEADER, &self.csrf)
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    /// Calls a tool the way the page does: for the connection it shows.
    async fn tool(&self, name: &str, arguments: Value) -> (StatusCode, Value) {
        let (_, list) = self.get("/api/connections").await;
        let connection = list["activeId"].as_str().unwrap_or("none").to_owned();
        self.post(
            &format!("/api/remote/tools/{name}"),
            json!({"connection": connection, "arguments": arguments}),
        )
        .await
    }

    /// A successful tool answer; its `structuredContent`.
    async fn answer(&self, name: &str, arguments: Value) -> Value {
        let (status, body) = self.tool(name, arguments).await;
        assert_eq!(status, StatusCode::OK, "{name}: {body}");
        assert_eq!(body["isError"], json!(false), "{name}: {body}");
        body["structuredContent"].clone()
    }

    /// The tools the server offers this connection now (`/api/remote/info`
    /// asks the server again).
    async fn tool_names(&self) -> Vec<String> {
        let (status, body) = self.get("/api/remote/info").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect()
    }
}

/// The error code of a failed tool answer as ax-admin relays it.
fn relayed_error_code(tool: &str, body: &Value) -> Option<ax_mcp::tools::ErrorCode> {
    let reply = json!({
        "isError": body["isError"],
        "structuredContent": body["structuredContent"],
        "content": [{"type": "text", "text": body["text"]}],
    });
    ax_mcp::tools::reply_error_code(tool, &reply)
}

#[tokio::test]
async fn discovery_goes_through_the_proxy_for_a_reader() {
    let upstream = Upstream::start().await;
    let reader = Admin::connect(&upstream, "reader", CONTEXT_KEY).await;
    // Not offered by `tools/list`, and still answered (follow-up of R06).
    assert!(!reader
        .tool_names()
        .await
        .contains(&"ax_capabilities".to_owned()));
    let answer = reader.answer("ax_capabilities", json!({})).await;
    let sections = answer["deferredSections"]
        .as_array()
        .unwrap_or_else(|| panic!("deferredSections: {answer}"));
    // Five P13 sections and `learned_artifact_replication` (P14).
    assert_eq!(sections.len(), 6, "{answer}");
    assert_eq!(
        answer["caller"]["grants"]["admin"],
        json!(false),
        "{answer}"
    );
    assert_eq!(answer["caller"]["grants"]["read"], json!(true), "{answer}");
    // Any other unlisted tool is still refused by ax-admin itself.
    let (status, body) = reader.tool("ax_settings", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["code"], "unknown_tool", "{body}");
}

#[tokio::test]
async fn the_admin_switches_learned_memory_on_and_the_reader_pages_its_records() {
    let upstream = Upstream::start().await;
    let admin = Admin::connect(&upstream, "admin", ADMIN_KEY).await;
    let reader = Admin::connect(&upstream, "reader", CONTEXT_KEY).await;

    // Off: the reader is not offered the tool; the admin is, and `list`
    // answers `prohibited`.
    let settings = admin.answer("ax_settings", json!({})).await;
    assert_eq!(
        settings["status"]["modules"]["learnedMemory"]["enabled"],
        json!(false),
        "{settings}"
    );
    assert!(!reader
        .tool_names()
        .await
        .contains(&"ax_learned_memory".to_owned()));
    let (status, body) = reader
        .tool("ax_learned_memory", json!({"action": "list"}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["code"], "unknown_tool", "{body}");
    assert!(admin
        .tool_names()
        .await
        .contains(&"ax_learned_memory".to_owned()));
    let (status, body) = admin
        .tool("ax_learned_memory", json!({"action": "list"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["isError"], json!(true), "{body}");
    assert_eq!(
        relayed_error_code("ax_learned_memory", &body),
        Some(ax_mcp::tools::ErrorCode::Prohibited),
        "{body}"
    );

    // OD-36: the Settings page shows both switches read-only, and the
    // admin connection cannot set them; the server's refusal is passed
    // through unchanged.
    for key in [LAYER, LEARNED] {
        let row = settings["schema"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == key)
            .unwrap_or_else(|| panic!("{key}: {settings}"));
        assert_eq!(row["readOnly"], json!(true), "{row}");
        assert_eq!(
            row["readOnlyReason"],
            json!(ax_mcp::settings_tool::MACHINE_WIDE_REASON),
            "{row}"
        );
    }
    let (status, body) = admin
        .tool(
            "ax_settings",
            json!({"action": "set", "values": {LAYER: true, LEARNED: true}}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "forbidden", "{body}");
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|e| e.contains("`ax settings set` on the server")),
        "{body}"
    );
    assert_eq!(machine_config(), json!({}), "nothing was written");

    // Switched on on the server itself: the machine file as `ax settings
    // set` there writes it.
    let path = isolate().join("home").join(".ax").join("config.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        json!({"memoryProviders": {"enabled": true, "providers": {"learned": true}}}).to_string(),
    )
    .unwrap();
    let settings = admin.answer("ax_settings", json!({})).await;
    assert_eq!(
        settings["status"]["modules"]["learnedMemory"]["enabled"],
        json!(true),
        "{settings}"
    );

    // Records to page: two decisions, consolidated by the admin.
    for (title, body) in [
        ("Billing currency", "Invoices are issued monthly in euros."),
        ("Log retention", "Request logs are kept for thirty days."),
    ] {
        admin
            .answer(
                "ax_remember",
                json!({"kind": "decision", "title": title, "body": body}),
            )
            .await;
    }
    admin
        .answer("ax_learned_memory", json!({"action": "consolidate"}))
        .await;
    let page = admin
        .answer("ax_learned_memory", json!({"action": "list", "limit": 50}))
        .await;
    assert!(page["records"].is_array(), "{page}");

    // On: the reader is offered the tool after a refresh and reads.
    assert!(reader
        .tool_names()
        .await
        .contains(&"ax_learned_memory".to_owned()));
    let read = reader
        .answer("ax_learned_memory", json!({"action": "list", "limit": 50}))
        .await;
    let ids = |page: &Value| -> Vec<Value> {
        page["records"]
            .as_array()
            .map(|records| records.iter().map(|r| r["knowledge_id"].clone()).collect())
            .unwrap_or_default()
    };
    assert_eq!(ids(&read), ids(&page), "{read}");
    // An admin action stays refused, with the server's message unchanged.
    let (status, body) = reader
        .tool("ax_learned_memory", json!({"action": "consolidate"}))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "forbidden", "{body}");
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|e| e.contains("Tool is unavailable remotely")),
        "{body}"
    );
}

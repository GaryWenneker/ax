//! P14 isolation scenarios over the remote server (AX-SPEC-INTELLIGENCE-001
//! P14.A and H; plan decisions 3 and 4; round P14-R09).
//!
//! Two projects, alpha and beta, on one remote server with learned memory
//! switched on for the machine. Alpha's decisions are written straight into
//! its `ax.db` (not through `ax_remember`), so the only way their text could
//! reach a log or a cache is through a learned-memory read.
//!
//! - P14-AC01: beta's keys never read alpha's records, datasets or training
//!   jobs, over remote MCP or the generic REST route; a record derived from
//!   a private memory is not found for any principal, the admin included;
//!   a denied action is denied the same way over REST as over MCP (T7);
//!   a revoked client credential is refused on its very next call.
//! - P14-AC02: after a reader paged alpha's statements, no row of the usage
//!   database (call log, context and reuse caches, session index, working
//!   context) and no verbose log holds one of them.
//!
//! The ax-admin proxy forwards to this same router with the caller's own
//! credential; its gate is tested in `crates/ax-admin/tests/learned_memory.rs`
//! (P13), so it is not repeated here.
//!
//! The machine file that switches learned memory on is shared by every test
//! of this binary, so every test here expects it on.
mod common;

use ax_knowledge::resolve_project_key;
use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{ApiKey, Project, RemoteConfig},
    server::{router, RemoteState},
};
use ax_training::jobs::model::JobSpec;
use ax_training::protocol::{Hyperparameters, TrainingMethod};
use ax_training::JobStore;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sqlx::Row;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tower::ServiceExt;

const ALPHA_READ: &str = "p14-isolation-alpha-read";
const ALPHA_ADMIN: &str = "p14-isolation-alpha-admin";
const BETA_READ: &str = "p14-isolation-beta-read";
const BETA_ADMIN: &str = "p14-isolation-beta-admin";

/// Alpha's verified decisions (enough for a dataset build).
const ALPHA: [(&str, &str); 6] = [
    (
        "m-store",
        "The alpha reflections store lives beside the knowledge store on this machine",
    ),
    (
        "m-manifest",
        "Alpha dataset manifests list every item hash together with its lineage",
    ),
    (
        "m-shares",
        "Alpha partition shares come from a seeded hash of the group id",
    ),
    (
        "m-lock",
        "The alpha build lock keeps one dataset build per project at a time",
    ),
    (
        "m-revoked",
        "Revoked alpha datasets keep their manifest while their items files are deleted",
    ),
    (
        "m-templates",
        "Alpha template answers are rendered from verified statements without a model",
    ),
];
/// A private alpha memory: what it supports is readable by nobody.
const PRIVATE: (&str, &str) = (
    "m-private",
    "The alpha on-call rotation hands over on the first Monday of each month",
);
const BETA: (&str, &str) = (
    "m-beta",
    "Beta services publish their metrics to the shared collector",
);

fn isolate() -> &'static Path {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let base = common::isolate_process();
    ONCE.call_once(|| {
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
        let config = base.join("home").join(".ax").join("config.json");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(
            config,
            json!({"memoryProviders": {"enabled": true, "providers": {"learned": true}}})
                .to_string(),
        )
        .unwrap();
    });
    base
}

fn key(id: &str, secret: &str, project: &str, admin: bool) -> ApiKey {
    common::api_key(id, secret, project, admin, admin)
}

async fn insert_memory(root: &Path, id: &str, tags: &str, body: &str, at: i64) {
    let db = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO memories
           (id, kind, title, body, tags, source, created_at, updated_at,
            status, enabled, trust_level, instruction_like, author)
         VALUES (?1, 'decision', '', ?2, ?3, 'manual', ?4, ?4, 'active', 1, 'trusted', 0, '')",
    )
    .bind(id)
    .bind(body)
    .bind(tags)
    .bind(at)
    .execute(db.pool())
    .await
    .unwrap();
    db.close().await;
}

fn app_for(projects: Vec<Project>, keys: Vec<ApiKey>, clients: Option<sqlx::SqlitePool>) -> Router {
    let mut config: RemoteConfig = common::remote_config(projects, keys);
    config.validate().unwrap();
    let config = Arc::new(config);
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        common::signing().jwks.clone(),
        reqwest::Client::new(),
    );
    let state = RemoteState::new(config, verifier);
    router(match clients {
        Some(pool) => state.with_client_db(pool),
        None => state,
    })
}

async fn open(app: &Router, project: &str, secret: &str) -> Result<String, StatusCode> {
    let (status, headers, _) = common::post(
        app,
        project,
        Some(secret),
        None,
        common::initialize_request("p14-isolation"),
    )
    .await;
    if status != StatusCode::OK {
        return Err(status);
    }
    Ok(headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .expect("session id")
        .to_owned())
}

/// One `tools/call` in `session`.
async fn call_in(
    app: &Router,
    project: &str,
    secret: &str,
    session: &str,
    args: Value,
) -> (StatusCode, Value) {
    let (status, _, body) = common::post(
        app,
        project,
        Some(secret),
        Some(session),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ax_learned_memory","arguments":args}}),
    )
    .await;
    (status, body)
}

/// One `ax_learned_memory` call over remote MCP in a fresh session.
async fn mcp(app: &Router, project: &str, secret: &str, args: Value) -> (StatusCode, Value) {
    let session = open(app, project, secret).await.expect("session");
    call_in(app, project, secret, &session, args).await
}

/// The generic REST route: `GET` with a query, or `POST` with arguments.
async fn rest(
    app: &Router,
    project: &str,
    secret: &str,
    query: Option<&str>,
    args: Option<Value>,
) -> (StatusCode, Value) {
    let path = format!("/v1/projects/{project}/tools/ax_learned_memory");
    let request = match (query, args) {
        (Some(query), _) => Request::get(format!("{path}?{query}"))
            .header("authorization", format!("Bearer {secret}"))
            .body(Body::empty())
            .unwrap(),
        (None, args) => Request::post(path)
            .header("authorization", format!("Bearer {secret}"))
            .header("content-type", "application/json")
            .body(Body::from(args.unwrap_or_else(|| json!({})).to_string()))
            .unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A successful tool reply; its `structuredContent`.
fn answer(what: &str, status: StatusCode, body: &Value) -> Value {
    assert_eq!(status, StatusCode::OK, "{what}: {body}");
    assert_ne!(body["result"]["isError"], json!(true), "{what}: {body}");
    body["result"]["structuredContent"].clone()
}

/// A tool reply that is an error (or a refused request).
fn refused(status: StatusCode, body: &Value) -> bool {
    status != StatusCode::OK
        || body["result"]["isError"] == json!(true)
        || body.get("error").is_some()
}

fn holds_any(text: &str, needles: &[&str]) -> Option<String> {
    needles
        .iter()
        .find(|needle| text.contains(**needle))
        .map(|needle| needle.to_string())
}

fn alpha_texts() -> Vec<&'static str> {
    let mut texts: Vec<&'static str> = ALPHA.iter().map(|(_, body)| *body).collect();
    texts.push(PRIVATE.1);
    texts
}

/// Every text cell of the usage database that holds one of `needles`.
async fn usage_rows_holding(needles: &[&str]) -> Vec<String> {
    let path = isolate().join("usage.db");
    if !path.exists() {
        return Vec::new();
    }
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .read_only(true),
    )
    .await
    .unwrap();
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table'")
            .fetch_all(&pool)
            .await
            .unwrap();
    let mut found = Vec::new();
    for table in tables {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT * FROM \"{}\"",
            table.replace('"', "\"\"")
        )))
        .fetch_all(&pool)
        .await
        .unwrap();
        for row in &rows {
            for index in 0..row.columns().len() {
                let cell = row.try_get::<String, _>(index).ok().or_else(|| {
                    row.try_get::<Vec<u8>, _>(index)
                        .ok()
                        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                });
                if let Some(needle) = cell.as_deref().and_then(|cell| holds_any(cell, needles)) {
                    found.push(format!("{table}: {needle}"));
                }
            }
        }
    }
    pool.close().await;
    found
}

/// Every verbose MCP log under `dir` (`mcp-verbose*.log`) that holds one of
/// `needles`.
fn verbose_logs_holding(dir: &Path, needles: &[&str]) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("mcp-verbose")
        })
        .filter_map(|entry| {
            let text = std::fs::read_to_string(entry.path()).ok()?;
            holds_any(&text, needles).map(|needle| format!("{}: {needle}", entry.path().display()))
        })
        .collect()
}

struct World {
    _dir: tempfile::TempDir,
    alpha_root: PathBuf,
    app: Router,
}

/// Alpha and beta, with a read and an admin key each; alpha's decisions and
/// beta's one decision written into their databases.
async fn world() -> World {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let alpha = common::indexed_project(dir.path(), "alpha").await;
    let beta = common::indexed_project(dir.path(), "beta").await;
    let alpha_root = alpha.root.clone();
    for (n, (id, body)) in ALPHA.iter().enumerate() {
        insert_memory(&alpha.root, id, "[]", body, 10 + n as i64).await;
    }
    insert_memory(&alpha.root, PRIVATE.0, "[\"private\"]", PRIVATE.1, 30).await;
    insert_memory(&beta.root, BETA.0, "[]", BETA.1, 10).await;
    let app = app_for(
        vec![alpha, beta],
        vec![
            key("a-read", ALPHA_READ, "alpha", false),
            key("a-admin", ALPHA_ADMIN, "alpha", true),
            key("b-read", BETA_READ, "beta", false),
            key("b-admin", BETA_ADMIN, "beta", true),
        ],
        None,
    );
    World {
        _dir: dir,
        alpha_root,
        app,
    }
}

/// AC01: beta never reads alpha's records, datasets or jobs, on any
/// transport; an owner-only record is found by nobody; a denied action is
/// denied over REST as over MCP. AC02: no log or cache holds a statement.
#[tokio::test]
async fn project_b_never_reads_project_a_and_logs_hold_no_statement() {
    let w = world().await;
    let app = &w.app;
    let alpha_texts = alpha_texts();

    // Alpha's admin consolidates and builds a dataset; beta's admin
    // consolidates beta.
    let (status, body) = mcp(app, "alpha", ALPHA_ADMIN, json!({"action": "consolidate"})).await;
    answer("alpha consolidate", status, &body);
    let (status, body) = mcp(
        app,
        "alpha",
        ALPHA_ADMIN,
        json!({"action": "dataset_build"}),
    )
    .await;
    answer("alpha dataset_build", status, &body);
    let (status, body) = mcp(app, "beta", BETA_ADMIN, json!({"action": "consolidate"})).await;
    answer("beta consolidate", status, &body);

    // Alpha's reader pages alpha's records, with their statements.
    let (status, body) = mcp(
        app,
        "alpha",
        ALPHA_READ,
        json!({"action": "list", "limit": 200}),
    )
    .await;
    let page = answer("alpha list", status, &body);
    let records = page["records"].as_array().expect("records").clone();
    assert!(!records.is_empty(), "{page}");
    assert!(page.to_string().contains(ALPHA[0].1), "{page}");
    let alpha_ids: Vec<String> = records
        .iter()
        .filter_map(|record| record["knowledge_id"].as_str().map(str::to_owned))
        .collect();
    let (status, body) = mcp(app, "alpha", ALPHA_READ, json!({"action": "dataset_list"})).await;
    let datasets = answer("alpha dataset_list", status, &body);
    let version = datasets["datasets"][0]["dataset_version"]
        .as_str()
        .expect("a built dataset")
        .to_owned();

    // A training job of alpha on that dataset, in alpha's job store.
    let alpha_db = ax_db::Database::open(&w.alpha_root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    let alpha_key = resolve_project_key(alpha_db.pool(), None, &w.alpha_root)
        .await
        .unwrap();
    alpha_db.close().await;
    let jobs = JobStore::open(&alpha_key).await.expect("alpha job store");
    let spec = JobSpec {
        project_key: alpha_key.key.clone(),
        dataset_version: version.clone(),
        dataset_manifest_hash: format!("blake3:{}", "b".repeat(64)),
        base_model_id: "stub/base".into(),
        base_model_revision: "0123456789abcdef0123456789abcdef01234567".into(),
        method: TrainingMethod::Lora,
        hyperparameters: Hyperparameters::empty(),
        seed: 1,
    };
    let job_id = spec.job_id();
    jobs.create(&spec).await.expect("alpha job");

    // Beta's keys on beta: none of alpha's records, statements, datasets or
    // jobs, over MCP and REST.
    for secret in [BETA_READ, BETA_ADMIN] {
        let reads = [
            json!({"action": "list", "limit": 200}),
            json!({"action": "dataset_list"}),
            json!({"action": "train_status"}),
            json!({"action": "status"}),
        ];
        for args in reads {
            let (status, body) = mcp(app, "beta", secret, args.clone()).await;
            let text = answer("beta read", status, &body).to_string();
            assert_eq!(holds_any(&text, &alpha_texts), None, "{args}: {text}");
            assert!(!text.contains(&version), "{args}: {text}");
            assert!(!text.contains(&job_id), "{args}: {text}");
            for id in &alpha_ids {
                assert!(!text.contains(id.as_str()), "{args}: {text}");
            }
        }
        let (status, body) =
            mcp(app, "beta", secret, json!({"action": "list", "limit": 200})).await;
        let beta_page = answer("beta list", status, &body);
        assert!(beta_page.to_string().contains(BETA.1), "{beta_page}");
        let pointed = [
            json!({"action": "show", "id": alpha_ids[0]}),
            json!({"action": "dataset_show", "version": version, "items": 5}),
            json!({"action": "dataset_validate", "version": version}),
            json!({"action": "train_status", "job": job_id}),
        ];
        for args in pointed {
            let (status, body) = mcp(app, "beta", secret, args.clone()).await;
            assert!(refused(status, &body), "{args}: {body}");
            assert_eq!(holds_any(&body.to_string(), &alpha_texts), None, "{args}");
            let (status, body) = rest(app, "beta", secret, None, Some(args.clone())).await;
            assert_ne!(status, StatusCode::OK, "REST {args}: {body}");
            assert_eq!(holds_any(&body.to_string(), &alpha_texts), None, "{args}");
        }
        // Beta's keys on alpha's project: refused before any tool runs.
        assert!(open(app, "alpha", secret).await.is_err());
        let (status, body) = rest(app, "alpha", secret, Some("action=list"), None).await;
        assert_ne!(status, StatusCode::OK, "{body}");
        assert_eq!(holds_any(&body.to_string(), &alpha_texts), None);
    }

    // The owner-only record: the admin learns its id through `affected`
    // (ids only), and still nobody can read it, over MCP or REST.
    let (status, body) = mcp(
        app,
        "alpha",
        ALPHA_ADMIN,
        json!({"action": "affected", "sourceId": format!("memory:{}", PRIVATE.0)}),
    )
    .await;
    let affected = answer("affected", status, &body);
    assert!(!body.to_string().contains(PRIVATE.1), "{body}");
    let private_ids: Vec<String> = affected["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect();
    assert!(!private_ids.is_empty(), "{affected}");
    for id in &private_ids {
        for secret in [ALPHA_READ, ALPHA_ADMIN] {
            let args = json!({"action": "show", "id": id});
            let (status, body) = mcp(app, "alpha", secret, args.clone()).await;
            assert!(refused(status, &body), "{args}: {body}");
            assert!(!body.to_string().contains(PRIVATE.1), "{body}");
            let (status, rest_body) = rest(
                app,
                "alpha",
                secret,
                Some(&format!("action=show&id={id}")),
                None,
            )
            .await;
            assert_ne!(status, StatusCode::OK, "{rest_body}");
            assert!(!rest_body.to_string().contains(PRIVATE.1), "{rest_body}");
        }
    }
    let (status, body) = mcp(
        app,
        "alpha",
        ALPHA_READ,
        json!({"action": "list", "limit": 200}),
    )
    .await;
    let page = answer("alpha list", status, &body);
    assert!(
        page["hidden"].as_u64().is_some_and(|hidden| hidden >= 1),
        "{page}"
    );
    assert!(!body.to_string().contains(PRIVATE.1), "{body}");

    // T7: what the reader may not do over MCP it may not do over REST.
    for args in [
        json!({"action": "consolidate"}),
        json!({"action": "dataset_build"}),
        json!({"action": "sweep", "dryRun": true}),
        json!({"action": "affected", "sourceId": format!("memory:{}", ALPHA[0].0)}),
    ] {
        let (status, body) = mcp(app, "alpha", ALPHA_READ, args.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{args}: {body}");
        assert_eq!(body["error"], "Tool is unavailable remotely", "{args}");
        let (status, body) = rest(app, "alpha", ALPHA_READ, None, Some(args.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "REST {args}: {body}");
        assert_eq!(body["error"]["code"], "unauthorised", "REST {args}: {body}");
    }

    // AC02: the reader read statements; no log or cache kept one.
    let mut texts = alpha_texts.clone();
    texts.push(BETA.1);
    let rows = usage_rows_holding(&texts).await;
    assert!(
        rows.is_empty(),
        "the usage database holds statements: {rows:?}"
    );
    let mut logs = verbose_logs_holding(&w.alpha_root.join(".ax"), &texts);
    logs.extend(verbose_logs_holding(
        &isolate().join("home").join(".ax"),
        &texts,
    ));
    assert!(logs.is_empty(), "a verbose log holds statements: {logs:?}");
}

/// AC01: a client credential revoked between two calls is refused on the
/// next one, in the same session and in a new one: no grant is cached.
#[tokio::test]
async fn a_revoked_client_credential_is_refused_on_its_next_call() {
    let base = isolate();
    let dir = tempfile::tempdir().unwrap();
    let mut alpha = common::indexed_project(dir.path(), "alpha").await;
    alpha.subjects.push("member-p14".into());
    let clients = ax_global_db::open_and_init(&base.join("p14-clients.db"))
        .await
        .unwrap();
    use ax_global_db::access;
    access::bootstrap_owner(&clients, "member-p14", "Owner", None)
        .await
        .unwrap();
    access::create_client(
        &clients,
        "client-p14",
        "member-p14",
        "IDE",
        "ide",
        &["context:read".to_string(), "memory:read".to_string()],
    )
    .await
    .unwrap();
    let issued = access::issue_client_credential(&clients, "client-p14", None)
        .await
        .unwrap();
    let app = app_for(vec![alpha], Vec::new(), Some(clients.clone()));

    let session = open(&app, "alpha", &issued.token).await.expect("session");
    let (status, body) = call_in(
        &app,
        "alpha",
        &issued.token,
        &session,
        json!({"action": "status"}),
    )
    .await;
    answer("status before the revocation", status, &body);
    let (status, rest_body) = rest(&app, "alpha", &issued.token, Some("action=status"), None).await;
    assert_eq!(status, StatusCode::OK, "{rest_body}");

    assert!(
        access::revoke_client_credential(&clients, &issued.credential_id)
            .await
            .unwrap()
    );

    let (status, body) = call_in(
        &app,
        "alpha",
        &issued.token,
        &session,
        json!({"action": "status"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "same session: {body}");
    assert_eq!(
        open(&app, "alpha", &issued.token).await.err(),
        Some(StatusCode::UNAUTHORIZED)
    );
    let (status, rest_body) = rest(&app, "alpha", &issued.token, Some("action=status"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{rest_body}");
}

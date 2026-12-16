//! Who may change global rules and skills through the Command Center
//! (docs/specs/global-policy-managers/SPEC.md, part C): the person at this
//! computer while web sign-in is off, and otherwise an owner or a member an
//! owner appointed. Separate process: these tests set environment variables.

use std::net::SocketAddr;
use std::sync::{Mutex, MutexGuard};

use ax_global_db::access::{self, MemberRole};
use ax_global_db::policy::{self as gp, PolicyKind};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::Value;
use sqlx::SqlitePool;
use tower::ServiceExt;
use tower_http::cors::CorsLayer;

const OWNER: &str = "owner";
const LOOPBACK: &str = "127.0.0.1:50000";
const LAN: &str = "198.51.100.50:4000";
const ORIGIN: (&str, &str) = ("origin", "http://127.0.0.1:7070");

fn env_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

struct Fixture {
    _dir: tempfile::TempDir,
    app: Router,
    pool: SqlitePool,
}

/// A hub with an owner, an admin, a member and a read-only member. Web
/// sign-in is on when `login` is set.
async fn fixture(login: bool) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let root = dir.join("proj");
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let global = dir.join("global.db");
    std::env::set_var("HOME", &dir);
    std::env::set_var("AX_HOME_DIR", &dir);
    std::env::set_var("AX_GLOBAL_DB", &global);
    std::env::set_var("AX_NO_IDE_PANEL", "1");
    std::env::remove_var("AX_SHARE_TOKEN");
    std::env::remove_var("AX_WEB_AUTH_ORIGIN");
    std::env::remove_var("AX_WEB_ALLOWED_HOSTS");
    ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    let pool = ax_global_db::open_and_init(&global).await.unwrap();
    access::bootstrap_owner(&pool, OWNER, "Owner", None)
        .await
        .unwrap();
    for (id, role) in [
        ("admin-1", MemberRole::Admin),
        ("member-1", MemberRole::Member),
        ("reader-1", MemberRole::Readonly),
    ] {
        access::create_member(&pool, id, id, None, role)
            .await
            .unwrap();
    }
    let app = ax_web::WebHub::open(root, false, 7070)
        .await
        .unwrap()
        .nest_routers(CorsLayer::new());
    if login {
        sqlx::query("INSERT OR REPLACE INTO web_auth_settings(singleton,enabled) VALUES (1,1)")
            .execute(&pool)
            .await
            .unwrap();
    }
    Fixture {
        _dir: tmp,
        app,
        pool,
    }
}

/// A signed-in browser session of `member`, as its cookie header.
async fn session(pool: &SqlitePool, member: &str) -> String {
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    sqlx::query(
        "INSERT INTO web_sessions (id, token_hash, member_id, expires_at)
         VALUES (?, ?, ?, unixepoch() + 3600)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(blake3::hash(token.as_bytes()).to_hex().to_string())
    .bind(member)
    .execute(pool)
    .await
    .unwrap();
    format!("ax_web_session={token}")
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    peer: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:7070")
        .header("content-type", "application/json");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut req = builder.body(Body::from(body.to_string())).unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let json = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, json)
}

fn rule(id: &str, body: &str) -> String {
    serde_json::json!({
        "frontmatter": { "id": id, "level": "INFO", "alwaysApply": true },
        "body": format!("# {id}\n\n{body}\n"),
    })
    .to_string()
}

fn skill(name: &str, body: &str) -> String {
    serde_json::json!({
        "frontmatter": { "name": name, "description": "A global skill." },
        "body": format!("# {name}\n\n{body}\n"),
    })
    .to_string()
}

async fn stored(pool: &SqlitePool, kind: PolicyKind, id: &str) -> Option<String> {
    let sql = match kind {
        PolicyKind::Rules => {
            "SELECT payload FROM global_policy_rules WHERE item_id = ? AND level = 'global'"
        }
        PolicyKind::Skills => {
            "SELECT payload FROM global_policy_skills WHERE item_id = ? AND level = 'global'"
        }
    };
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap()
}

async fn denials(pool: &SqlitePool, member: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM security_audit_log
         WHERE event_type = 'authorization.denied' AND actor_member_id = ? AND subject_id = ?",
    )
    .bind(member)
    .bind(access::GLOBAL_POLICY_SCOPE)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn refused(status: StatusCode, body: &Value) {
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "global_policy_forbidden", "{body}");
}

/// C1: with sign-in off, the person at this computer keeps changing global
/// rules and skills without any setup.
#[tokio::test]
#[allow(clippy::await_holding_lock)] // process-global env; the guard must cover the awaits
async fn the_local_owner_changes_global_policy_without_signing_in() {
    let _lock = env_lock();
    let f = fixture(false).await;
    let (status, body) = call(
        &f.app,
        "PUT",
        "/api/policy/rules/g-rule?origin=global",
        LOOPBACK,
        &[],
        &rule("g-rule", "first"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(
        &f.app,
        "PUT",
        "/api/policy/skills/g-skill?origin=global",
        LOOPBACK,
        &[],
        &skill("g-skill", "first"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(stored(&f.pool, PolicyKind::Rules, "g-rule").await.is_some());
    assert!(stored(&f.pool, PolicyKind::Skills, "g-skill")
        .await
        .is_some());
    let (status, body) = call(
        &f.app,
        "POST",
        "/api/policy/copies/delete",
        LOOPBACK,
        &[],
        r#"{"kind":"rule","id":"g-rule"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(stored(&f.pool, PolicyKind::Rules, "g-rule").await.is_none());
}

/// C2: a share link is not an owner, on this computer's network or elsewhere.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn a_share_link_from_another_computer_cannot_change_global_policy() {
    let _lock = env_lock();
    let f = fixture(false).await;
    std::env::set_var("AX_SHARE_TOKEN", "s3cret");
    let shared = [("authorization", "Bearer s3cret")];
    let mut results = Vec::new();
    for (method, uri, body) in [
        (
            "PUT",
            "/api/policy/rules/g-rule?origin=global",
            rule("g-rule", "x"),
        ),
        (
            "PUT",
            "/api/policy/skills/g-skill?origin=global",
            skill("g-skill", "x"),
        ),
        (
            "POST",
            "/api/policy/relocate",
            r#"{"kind":"rule","id":"g-rule","to":"global"}"#.to_string(),
        ),
        (
            "POST",
            "/api/policy/copies/delete",
            r#"{"kind":"rule","id":"g-rule"}"#.to_string(),
        ),
        (
            "PUT",
            "/dav/global/rules/g-rule.md",
            "---\nid: g-rule\nlevel: INFO\n---\n# g-rule\n".to_string(),
        ),
    ] {
        results.push((uri, call(&f.app, method, uri, LAN, &shared, &body).await));
    }
    std::env::remove_var("AX_SHARE_TOKEN");
    for (uri, (status, body)) in results {
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {body}");
        assert_eq!(body["code"], "global_policy_forbidden", "{uri}: {body}");
    }
    assert!(stored(&f.pool, PolicyKind::Rules, "g-rule").await.is_none());
    assert!(stored(&f.pool, PolicyKind::Skills, "g-skill")
        .await
        .is_none());
}

/// C3: with sign-in on, an owner and an appointed manager may; any other
/// member is refused and the refusal is recorded. Revoking works at once.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn signed_in_members_need_ownership_or_an_appointment() {
    let _lock = env_lock();
    let f = fixture(true).await;
    let owner = session(&f.pool, OWNER).await;
    let member = session(&f.pool, "member-1").await;
    let as_owner = [("cookie", owner.as_str()), ORIGIN];
    let as_member = [("cookie", member.as_str()), ORIGIN];
    let uri = "/api/policy/rules/g-rule?origin=global";

    let (status, body) = call(&f.app, "PUT", uri, LAN, &as_owner, &rule("g-rule", "owner")).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = call(&f.app, "PUT", uri, LAN, &as_member, &rule("g-rule", "no")).await;
    refused(status, &body);
    assert!(body["error"].as_str().unwrap().contains("owner"), "{body}");
    assert_eq!(denials(&f.pool, "member-1").await, 1);
    let kept = stored(&f.pool, PolicyKind::Rules, "g-rule").await.unwrap();
    assert!(kept.contains("owner") && !kept.contains("no\\n"), "{kept}");

    assert!(
        access::grant_global_policy_manager(&f.pool, "member-1", OWNER)
            .await
            .unwrap()
    );
    let (status, body) = call(
        &f.app,
        "PUT",
        uri,
        LAN,
        &as_member,
        &rule("g-rule", "manager"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let kept = stored(&f.pool, PolicyKind::Rules, "g-rule").await.unwrap();
    assert!(kept.contains("manager"), "{kept}");

    assert!(access::revoke_global_policy_manager(&f.pool, "member-1")
        .await
        .unwrap());
    let (status, body) = call(&f.app, "PUT", uri, LAN, &as_member, &rule("g-rule", "late")).await;
    refused(status, &body);
    assert_eq!(denials(&f.pool, "member-1").await, 2);
}

/// C3: sitting at the computer does not replace signing in once sign-in is on.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn a_signed_in_member_at_this_computer_is_still_only_a_member() {
    let _lock = env_lock();
    let f = fixture(true).await;
    let member = session(&f.pool, "member-1").await;
    let as_member = [("cookie", member.as_str()), ORIGIN];
    let (status, body) = call(
        &f.app,
        "PUT",
        "/api/policy/skills/g-skill?origin=global",
        LOOPBACK,
        &as_member,
        &skill("g-skill", "x"),
    )
    .await;
    refused(status, &body);
    assert!(stored(&f.pool, PolicyKind::Skills, "g-skill")
        .await
        .is_none());
}

/// C4: every Command Center path that writes the global level is guarded,
/// and each one works for an appointed manager.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn every_global_write_path_asks_the_guard() {
    let _lock = env_lock();
    let f = fixture(true).await;
    let machine = gp::ensure_project(
        &f.pool,
        std::path::Path::new(&std::env::var("HOME").unwrap()),
    )
    .await
    .unwrap();
    let seed = serde_json::json!({
        "frontmatter": { "id": "seed", "level": "INFO" },
        "body": "# seed\n",
        "raw": "---\nid: seed\nlevel: INFO\n---\n# seed\n",
    });
    let flat = gp::flatten_list_item(seed, PolicyKind::Rules, "seed");
    gp::upsert_policy_item(&f.pool, machine, PolicyKind::Rules, "seed", &flat)
        .await
        .unwrap();
    let member = session(&f.pool, "member-1").await;
    let as_member = [("cookie", member.as_str()), ORIGIN];
    let page = "Edited through the vault.";
    let moved = [
        ("cookie", member.as_str()),
        ORIGIN,
        ("destination", "/dav/global/rules/moved.md"),
    ];

    let (status, body) = call(
        &f.app,
        "POST",
        "/api/policy/relocate",
        LAN,
        &as_member,
        r#"{"kind":"rule","id":"seed","to":"project"}"#,
    )
    .await;
    refused(status, &body);
    let (status, body) = call(
        &f.app,
        "POST",
        "/api/policy/copies/delete",
        LAN,
        &as_member,
        r#"{"kind":"rule","id":"seed"}"#,
    )
    .await;
    refused(status, &body);
    let (status, body) = call(
        &f.app,
        "PUT",
        "/dav/global/rules/seed.md",
        LAN,
        &as_member,
        page,
    )
    .await;
    refused(status, &body);
    let (status, body) = call(
        &f.app,
        "DELETE",
        "/dav/global/rules/seed.md",
        LAN,
        &as_member,
        "",
    )
    .await;
    refused(status, &body);
    let (status, body) = call(&f.app, "MOVE", "/dav/rules/any.md", LAN, &moved, "").await;
    refused(status, &body);
    let kept = stored(&f.pool, PolicyKind::Rules, "seed").await.unwrap();
    assert!(!kept.contains("Edited through the vault"), "{kept}");

    access::grant_global_policy_manager(&f.pool, "member-1", OWNER)
        .await
        .unwrap();
    let (status, body) = call(
        &f.app,
        "PUT",
        "/dav/global/rules/seed.md",
        LAN,
        &as_member,
        page,
    )
    .await;
    assert!(status.is_success(), "{status}: {body}");
    let saved = stored(&f.pool, PolicyKind::Rules, "seed").await.unwrap();
    assert!(saved.contains("Edited through the vault"), "{saved}");
    let (status, body) = call(
        &f.app,
        "POST",
        "/api/policy/copies/delete",
        LAN,
        &as_member,
        &serde_json::json!({ "kind": "rule", "id": "seed", "project_id": machine, "projectId": machine })
            .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(stored(&f.pool, PolicyKind::Rules, "seed").await.is_none());
}

/// With sign-in on, a share token still reaches the vault. It is not an
/// identity: it changes a global page only from this computer itself, which is
/// the drive the owner mounted.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn a_share_token_changes_global_pages_only_from_this_computer() {
    let _lock = env_lock();
    let f = fixture(true).await;
    let machine = gp::ensure_project(
        &f.pool,
        std::path::Path::new(&std::env::var("HOME").unwrap()),
    )
    .await
    .unwrap();
    let seed = serde_json::json!({
        "frontmatter": { "id": "seed", "level": "INFO" },
        "body": "# seed\n",
        "raw": "---\nid: seed\nlevel: INFO\n---\n# seed\n",
    });
    let flat = gp::flatten_list_item(seed, PolicyKind::Rules, "seed");
    gp::upsert_policy_item(&f.pool, machine, PolicyKind::Rules, "seed", &flat)
        .await
        .unwrap();
    std::env::set_var("AX_SHARE_TOKEN", "s3cret");
    let shared = [("authorization", "Bearer s3cret")];
    let uri = "/dav/global/rules/seed.md";
    let far = call(&f.app, "PUT", uri, LAN, &shared, "From another computer.").await;
    let proxied = [shared[0], ("x-forwarded-for", "203.0.113.7")];
    let tunnel = call(&f.app, "PUT", uri, LOOPBACK, &proxied, "Through a tunnel.").await;
    let kept = stored(&f.pool, PolicyKind::Rules, "seed").await.unwrap();
    let near = call(
        &f.app,
        "PUT",
        uri,
        LOOPBACK,
        &shared,
        "From the mounted drive.",
    )
    .await;
    let rest = call(
        &f.app,
        "PUT",
        "/api/policy/rules/seed?origin=global",
        LOOPBACK,
        &shared,
        &rule("seed", "Through the API."),
    )
    .await;
    std::env::remove_var("AX_SHARE_TOKEN");
    refused(far.0, &far.1);
    refused(tunnel.0, &tunnel.1);
    assert!(
        !kept.contains("another computer") && !kept.contains("tunnel"),
        "{kept}"
    );
    assert!(near.0.is_success(), "{}: {}", near.0, near.1);
    // The API itself still needs a signed-in member.
    assert_eq!(rest.0, StatusCode::UNAUTHORIZED, "{}", rest.1);
    let saved = stored(&f.pool, PolicyKind::Rules, "seed").await.unwrap();
    assert!(saved.contains("From the mounted drive."), "{saved}");
}

/// A project's own rules are not global policy: the guard leaves them alone.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn project_rules_stay_open_to_members() {
    let _lock = env_lock();
    let f = fixture(true).await;
    let member = session(&f.pool, "member-1").await;
    let as_member = [("cookie", member.as_str()), ORIGIN];
    let (status, body) = call(
        &f.app,
        "POST",
        "/api/policy/rules",
        LAN,
        &as_member,
        &rule("mine", "project rule"),
    )
    .await;
    assert!(status.is_success(), "{status}: {body}");
}

/// C5: only an owner appoints and revokes; the list shows who was appointed.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn only_an_owner_appoints_and_revokes_managers() {
    let _lock = env_lock();
    let f = fixture(true).await;
    let owner = session(&f.pool, OWNER).await;
    let admin = session(&f.pool, "admin-1").await;
    let (_, body) = call(
        &f.app,
        "GET",
        "/api/access/session",
        LAN,
        &[("cookie", owner.as_str())],
        "",
    )
    .await;
    let csrf = body["csrf"].as_str().unwrap().to_string();
    let as_owner = [
        ("cookie", owner.as_str()),
        ORIGIN,
        ("x-ax-access-csrf", csrf.as_str()),
    ];
    let as_admin = [
        ("cookie", admin.as_str()),
        ORIGIN,
        ("x-ax-access-csrf", csrf.as_str()),
    ];
    let target = "/api/access/global-policy/member-1";

    let (status, body) = call(&f.app, "PUT", target, LAN, &as_admin, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"].as_str().unwrap().contains("Only an owner"));
    assert!(!access::may_manage_global_policy(&f.pool, "member-1")
        .await
        .unwrap());

    let (status, body) = call(&f.app, "PUT", target, LAN, &as_owner, "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["changed"], true);
    assert!(access::may_manage_global_policy(&f.pool, "member-1")
        .await
        .unwrap());
    let (status, body) = call(
        &f.app,
        "GET",
        "/api/access/global-policy",
        LAN,
        &as_admin,
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["managers"][0]["member_id"], "member-1");
    assert_eq!(body["managers"][0]["granted_by"], OWNER);
    assert_eq!(body["owner"], false, "an admin is told it cannot appoint");
    let (_, body) = call(
        &f.app,
        "GET",
        "/api/access/global-policy",
        LAN,
        &as_owner,
        "",
    )
    .await;
    assert_eq!(body["owner"], true);

    let (status, body) = call(
        &f.app,
        "PUT",
        "/api/access/global-policy/reader-1",
        LAN,
        &as_owner,
        "",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["error"].as_str().unwrap().contains("read-only"));

    let (status, body) = call(&f.app, "DELETE", target, LAN, &as_admin, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = call(&f.app, "DELETE", target, LAN, &as_owner, "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!access::may_manage_global_policy(&f.pool, "member-1")
        .await
        .unwrap());

    let events: Vec<String> = sqlx::query_scalar(
        "SELECT event_type FROM security_audit_log WHERE subject_id = 'member-1' ORDER BY id",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        events,
        [
            "authorization.denied",
            "global_policy.manager_granted",
            "authorization.denied",
            "global_policy.manager_revoked"
        ]
    );
}

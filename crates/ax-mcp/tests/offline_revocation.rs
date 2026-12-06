//! P04-C01-F02: a remote `ax_offline import` records the caller's principal
//! with every event, and the check the remote server registers denies an
//! event whose uploader was revoked before the import, or cannot be checked.
//!
//! The check is registered for the whole process, so this binary holds one
//! test only.
use ax_core::Ax;
use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{OAuthConfig, RemoteConfig},
    server::RemoteState,
};
use ax_offline::{Event, EventType, ReceiptStatus, Spool, SpoolDir};
use serde_json::json;
use std::sync::Arc;

fn state(pool: sqlx::SqlitePool) -> RemoteState {
    let config = Arc::new(RemoteConfig {
        public_url: "https://ax.example.com".into(),
        oauth: OAuthConfig {
            built_in: false,
            issuer: "https://issuer.example.com/".into(),
            jwks_uri: "https://issuer.example.com/jwks".into(),
            clock_skew_seconds: ax_mcp::remote::config::DEFAULT_CLOCK_SKEW_SECONDS,
        },
        projects: vec![],
        api_keys: vec![],
        allowed_origins: vec![],
        client_address_header: None,
    });
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        jsonwebtoken::jwk::JwkSet { keys: vec![] },
        reqwest::Client::new(),
    );
    RemoteState::new(config, verifier).with_client_db(pool)
}

/// Upload `event` through `ax_offline import` as the client `principal`
/// with a memory write grant, as the remote server runs the request.
async fn upload(ax: &Ax, principal: &str, event: &Event) {
    let memory_write = |scope: &str| scope == "memory:write";
    let submitter = ax_mcp::offline_tool::remote_submitter(true, false, Some(&memory_write));
    let params = json!({
        "action": "import",
        "events": [{
            "eventId": event.event_id,
            "body": serde_json::to_string(event).unwrap(),
        }],
    });
    ax_mcp::offline_tool::with_remote_caller(
        submitter,
        principal.to_string(),
        ax_mcp::offline_tool::offline_tool(ax, params),
    )
    .await
    .unwrap();
}

fn decision(project: &str, sequence: u64, body: &str) -> Event {
    let mut e = Event::new(
        EventType::DecisionRecorded,
        project,
        "offline:remote-agent",
        sequence,
        "remote-agent",
        json!({ "body": body }),
    );
    e.session_id = Some("offline:remote-chat".into());
    e
}

async fn memories_with_body(pool: &sqlx::SqlitePool, body: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE body = ?")
        .bind(body)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn in_conflicts(spool: &Spool, event: &Event) -> bool {
    spool
        .dir(SpoolDir::Conflicts)
        .join(format!("{}.json", event.event_id))
        .exists()
}

#[tokio::test]
async fn a_remote_upload_is_checked_against_its_uploader_at_import() {
    let base = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(base.path().join("home")).unwrap();
    std::env::set_var("AX_HOME_DIR", base.path().join("home"));
    std::env::set_var("AX_USAGE_DB", base.path().join("usage.db"));
    std::env::set_var("AX_GLOBAL_DB", base.path().join("global.db"));

    let dir = tempfile::tempdir().unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    let root = ax.project_root().to_path_buf();
    if ax_offline::config::offline_refusal(&root).is_some() {
        // The developer's machine settings forbid the offline transport.
        return;
    }

    use ax_global_db::access;
    let clients = ax_global_db::open_and_init(&base.path().join("clients.db"))
        .await
        .unwrap();
    access::bootstrap_owner(&clients, "owner", "Owner", None)
        .await
        .unwrap();
    let write = ["memory:write".to_string()];
    for client in ["c-active", "c-leaving"] {
        access::create_client(&clients, client, "owner", "IDE", "ide", &write)
            .await
            .unwrap();
    }
    let server = state(clients.clone());
    ax_memory::offline::set_principal_check(Some(server.principal_check()));

    let project = ax_memory::offline::project_identity(ax.db_pool())
        .await
        .unwrap();

    // An active uploader: applied, and its principal is on record.
    let kept = decision(&project, 0, "Uploaded by an active client.");
    upload(&ax, "client:c-active", &kept).await;
    let spool = Spool::open(&root, ax_offline::config::load(&root).config.limits()).unwrap();
    assert_eq!(
        spool.receipt(&kept.event_id).unwrap().unwrap().status,
        ReceiptStatus::Accepted
    );
    assert_eq!(
        memories_with_body(ax.db_pool(), "Uploaded by an active client.").await,
        1
    );
    let record: Option<String> =
        sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = ?")
            .bind(format!("offline_submitter:{}", kept.event_id))
            .fetch_optional(ax.db_pool())
            .await
            .unwrap();
    assert!(
        record
            .as_deref()
            .is_some_and(|r| r.contains("client:c-active")),
        "{record:?}"
    );

    // Uploaded while active, waiting for a dependency, revoked before the
    // import: denied as `submitter_revoked` and set aside in conflicts/.
    let dependency = decision(&project, 1, "The dependency, written locally later.");
    let mut waiting = decision(&project, 2, "Uploaded before the revocation.");
    waiting.depends_on = vec![dependency.event_id.clone()];
    upload(&ax, "client:c-leaving", &waiting).await;
    assert_eq!(
        spool.receipt(&waiting.event_id).unwrap().unwrap().status,
        ReceiptStatus::Deferred
    );
    assert!(access::revoke_client(&clients, "c-leaving").await.unwrap());
    spool.publish(&dependency).unwrap();
    ax_usage::offline::sync(
        &root,
        ax.db_pool(),
        "manual",
        ax_memory::offline::SyncBudget::FULL,
    )
    .await;
    let receipt = spool.receipt(&waiting.event_id).unwrap().unwrap();
    assert_eq!(receipt.status, ReceiptStatus::Unauthorized);
    assert_eq!(receipt.reason.as_deref(), Some("submitter_revoked"));
    assert!(in_conflicts(&spool, &waiting));
    assert_eq!(
        memories_with_body(ax.db_pool(), "Uploaded before the revocation.").await,
        0
    );

    // The client database cannot be read: nothing can say the uploader
    // still holds its access, so the event is denied as unverifiable.
    clients.close().await;
    let unchecked = decision(&project, 3, "Uploaded while the check is down.");
    upload(&ax, "client:c-active", &unchecked).await;
    ax_memory::offline::set_principal_check(None);
    let receipt = spool.receipt(&unchecked.event_id).unwrap().unwrap();
    assert_eq!(receipt.status, ReceiptStatus::Unauthorized);
    assert_eq!(receipt.reason.as_deref(), Some("submitter_unverifiable"));
    assert!(in_conflicts(&spool, &unchecked));
    assert_eq!(
        memories_with_body(ax.db_pool(), "Uploaded while the check is down.").await,
        0
    );
}

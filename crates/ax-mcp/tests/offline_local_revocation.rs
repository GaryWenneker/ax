//! P05-R06-F02: an import outside the remote server (`ax offline sync`, the
//! stdio MCP server) checks the principal a remote event was uploaded by
//! against this computer's stores: the global database for clients and
//! the announced remote server configuration for API keys. A revoked
//! uploader is denied; a local event without a principal is unaffected.
//!
//! The check is registered for the whole process, so this binary holds one
//! test only.
use ax_core::Ax;
use ax_offline::{Event, EventType, ReceiptStatus, Spool, SpoolDir};
use serde_json::json;

/// Upload `event` through `ax_offline import` as `principal` with a memory
/// write grant, as the remote server runs the request.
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

/// Announce a remote server started from `config`, as `ax mcp remote serve`
/// does in the runtime folder.
fn announce(runtime: &std::path::Path, config: &std::path::Path) {
    std::fs::create_dir_all(runtime).unwrap();
    std::fs::write(
        runtime.join("abc123.json"),
        json!({"version": 1, "state": "stopped", "start": {"configPath": config}}).to_string(),
    )
    .unwrap();
}

fn write_config(path: &std::path::Path, project_root: &std::path::Path, key_hash: &str) {
    std::fs::write(
        path,
        json!({
            "public_url": "https://ax.example.com",
            "oauth": {"issuer": "https://issuer.example.com/", "jwks_uri": "https://issuer.example.com/jwks"},
            "projects": [{"id": "alpha", "root": project_root, "subjects": ["ann"]}],
            "api_keys": [{"id": "ide", "sha256": key_hash, "projects": ["alpha"], "write": true}],
        })
        .to_string(),
    )
    .unwrap();
}

#[tokio::test]
async fn a_local_sync_checks_the_uploader_of_a_remote_event() {
    let base = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(base.path().join("home")).unwrap();
    std::env::set_var("AX_HOME_DIR", base.path().join("home"));
    std::env::set_var("AX_USAGE_DB", base.path().join("usage.db"));
    let global = base.path().join("global.db");
    std::env::set_var("AX_GLOBAL_DB", &global);
    let runtime = base.path().join("runtime");
    std::env::set_var("AX_REMOTE_RUNTIME_DIR", &runtime);

    let dir = tempfile::tempdir().unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    let root = ax.project_root().to_path_buf();
    if ax_offline::config::offline_refusal(&root).is_some() {
        // The developer's machine settings forbid the offline transport.
        return;
    }

    use ax_global_db::access;
    let clients = ax_global_db::open_and_init(&global).await.unwrap();
    access::bootstrap_owner(&clients, "owner", "Owner", None)
        .await
        .unwrap();
    let write = ["memory:write".to_string()];
    for client in ["c-active", "c-leaving"] {
        access::create_client(&clients, client, "owner", "IDE", "ide", &write)
            .await
            .unwrap();
    }
    let old_key = "aa".repeat(32);
    let config = base.path().join("remote.json");
    write_config(&config, &root, &old_key);
    announce(&runtime, &config);

    // As `ax offline sync` and the stdio MCP server do at start.
    ax_mcp::remote::auth::register_local_principal_check();

    let project = ax_memory::offline::project_identity(ax.db_pool())
        .await
        .unwrap();
    // The spool exists before the first upload, as after `ax offline init`.
    let (spool, _) = Spool::init(
        &root,
        Some(&project),
        ax_offline::config::load(&root).config.limits(),
    )
    .unwrap();
    let dependency = decision(&project, 0, "The dependency, captured locally later.");

    // Three uploads wait for the dependency: an active client, a client
    // revoked before the import, and an API key re-created under its id.
    let key_principal = format!(
        "key:ide:{}",
        ax_mcp::remote::auth::key_fingerprint(&old_key)
    );
    let mut kept = decision(&project, 1, "Uploaded by an active client.");
    let mut revoked = decision(&project, 2, "Uploaded before the revocation.");
    let mut rekeyed = decision(&project, 3, "Uploaded with a key since replaced.");
    for (event, principal) in [
        (&mut kept, "client:c-active"),
        (&mut revoked, "client:c-leaving"),
        (&mut rekeyed, key_principal.as_str()),
    ] {
        event.depends_on = vec![dependency.event_id.clone()];
        upload(&ax, principal, event).await;
        assert_eq!(
            spool.receipt(&event.event_id).unwrap().unwrap().status,
            ReceiptStatus::Deferred,
            "{principal}"
        );
    }
    assert!(access::revoke_client(&clients, "c-leaving").await.unwrap());
    write_config(&config, &root, &"bb".repeat(32));

    // A local capture without a principal; then the local sync.
    spool.publish(&dependency).unwrap();
    ax_usage::offline::sync(
        &root,
        ax.db_pool(),
        "manual",
        ax_memory::offline::SyncBudget::FULL,
    )
    .await;
    ax_memory::offline::set_principal_check(None);

    assert_eq!(
        spool.receipt(&dependency.event_id).unwrap().unwrap().status,
        ReceiptStatus::Accepted
    );
    assert_eq!(
        spool.receipt(&kept.event_id).unwrap().unwrap().status,
        ReceiptStatus::Accepted
    );
    assert_eq!(
        memories_with_body(ax.db_pool(), "Uploaded by an active client.").await,
        1
    );
    for event in [&revoked, &rekeyed] {
        let receipt = spool.receipt(&event.event_id).unwrap().unwrap();
        assert_eq!(receipt.status, ReceiptStatus::Unauthorized, "{receipt:?}");
        assert_eq!(receipt.reason.as_deref(), Some("submitter_revoked"));
        assert!(in_conflicts(&spool, event));
    }
    assert_eq!(
        memories_with_body(ax.db_pool(), "Uploaded before the revocation.").await,
        0
    );
    assert_eq!(
        memories_with_body(ax.db_pool(), "Uploaded with a key since replaced.").await,
        0
    );
}

//! P04-C01-F02: the uploading principal is stored with the submitter record,
//! and an import after its revocation denies the event.
//!
//! The principal check is registered for the whole process, so this binary
//! holds one test only (P05-R06-F14).

use ax_memory::offline::{project_identity, PrincipalStatus, SyncBudget, SyncOutcome};
use ax_offline::{Event, EventType, Limits, ReceiptStatus, RemoteGrants, Spool, Submitter};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};

static C1_REVOKED: AtomicBool = AtomicBool::new(false);

fn event(project: &str, sequence: u64, body: &str) -> Event {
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

fn memory_writer() -> Submitter {
    Submitter::Remote(RemoteGrants {
        write: true,
        admin: false,
        client_scopes: Some(vec!["memory:write".into()]),
    })
}

async fn memories_with_body(pool: &sqlx::SqlitePool, body: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE body = ?")
        .bind(body)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_event_uploaded_before_a_revocation_is_denied_at_import() {
    let usage = tempfile::tempdir().unwrap();
    std::env::set_var("AX_USAGE_DB", usage.path().join("usage.db"));
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = ax_db::Database::open(&root.join(".ax/ax.db"))
        .await
        .unwrap();
    let project = project_identity(db.pool()).await.unwrap();
    let (spool, _) = Spool::init(&root, Some(&project), Limits::default()).unwrap();
    if ax_offline::config::offline_refusal(&root).is_some() {
        // The developer's machine settings forbid the offline transport.
        return;
    }

    let check: ax_memory::offline::PrincipalCheck = std::sync::Arc::new(|principal: String| {
        Box::pin(async move {
            if principal == "client:c1" && C1_REVOKED.load(Ordering::SeqCst) {
                PrincipalStatus::Revoked
            } else {
                PrincipalStatus::Active
            }
        }) as std::pin::Pin<Box<dyn std::future::Future<Output = PrincipalStatus> + Send>>
    });
    ax_memory::offline::set_principal_check(Some(check));

    let local = event(&project, 0, "The dependency, written later.");
    let mut remote = event(&project, 1, "Uploaded before the revocation.");
    remote.depends_on = vec![local.event_id.clone()];
    let receipts = ax_usage::offline::import_submitted_as(
        &root,
        db.pool(),
        &[(
            remote.event_id.clone(),
            serde_json::to_string(&remote).unwrap(),
        )],
        None,
        &memory_writer(),
        Some("client:c1"),
    )
    .await
    .unwrap();
    assert_eq!(receipts[0].status, ReceiptStatus::Deferred, "{receipts:?}");
    let row: Option<String> =
        sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = ?")
            .bind(format!("offline_submitter:{}", remote.event_id))
            .fetch_optional(db.pool())
            .await
            .unwrap();
    let row = row.unwrap();
    assert!(row.contains("client:c1"), "{row}");

    C1_REVOKED.store(true, Ordering::SeqCst);
    spool.publish(&local).unwrap();
    let result = ax_usage::offline::sync(&root, db.pool(), "preflight", SyncBudget::FULL).await;
    ax_memory::offline::set_principal_check(None);
    let SyncOutcome::Ran(report) = result.outcome else {
        panic!("{:?}", result.outcome);
    };
    assert_eq!((report.accepted, report.unauthorized), (1, 1), "{report:?}");
    let receipt = spool.receipt(&remote.event_id).unwrap().unwrap();
    assert_eq!(receipt.status, ReceiptStatus::Unauthorized);
    assert_eq!(receipt.reason.as_deref(), Some("submitter_revoked"));
    assert_eq!(
        memories_with_body(db.pool(), "Uploaded before the revocation.").await,
        0
    );
}

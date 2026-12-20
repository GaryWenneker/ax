//! ax.bridge v2: `bridge.message` and `bridge.receipt` offline events are
//! imported once into the bridge store, as `origin=import`. An approval that
//! arrives offline is refused like one sent with the CLI: only AX Admin
//! writes the user's word.

use ax_memory::offline::project_identity;
use ax_offline::{Event, EventType, Limits, Spool, Trigger};
use ax_usage::bridge::{ops, store};
use serde_json::{json, Value};

fn usage_db_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("AX_USAGE_DB", dir.join("usage.db").display().to_string());
    });
}

fn envelope(
    id: &str,
    kind: &str,
    thread: &str,
    from: &str,
    to: &str,
    reply: Option<&str>,
    payload: Value,
) -> Value {
    let mut e = json!({
        "protocol": "ax.bridge", "schema_version": 1, "message_id": id, "thread_id": thread,
        "created_at": "2026-12-19T09:00:00Z", "from": {"agent": from}, "to": {"agent": to},
        "type": kind, "priority": "P2", "payload": payload
    });
    if let Some(r) = reply {
        e["in_reply_to"] = json!(r);
    }
    e
}

#[tokio::test]
async fn bridge_events_import_once_and_offline_approvals_are_refused() {
    usage_db_once();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = ax_db::Database::open(&root.join(".ax/ax.db"))
        .await
        .unwrap();
    let project = project_identity(db.pool()).await.unwrap();
    let spool = Spool::init(&root, Some(&project), Limits::default())
        .unwrap()
        .0;
    let event = |kind: EventType, seq: u64, payload: Value| {
        Event::new(kind, &project, "offline:bridge-test", seq, "codex", payload)
    };

    let request = "codex-20261219T090000Z-a1b2";
    let reply = "claude-20261219T090100Z-c3d4";
    let grant = "user-20261219T090200Z-e5f6";
    // The reply is published first: it waits for the request it answers.
    spool
        .publish(&event(
            EventType::BridgeMessage,
            1,
            envelope(
                reply,
                "task.accept",
                "T-801",
                "claude",
                "codex",
                Some(request),
                json!({"task_id": "T-801"}),
            ),
        ))
        .unwrap();
    spool
        .publish(&event(
            EventType::BridgeMessage,
            0,
            envelope(
                request,
                "task.request",
                "T-801",
                "codex",
                "claude",
                None,
                json!({
                "task_id": "T-801", "title": "Offline task", "goal": "g",
                "acceptance_criteria": ["a"], "autonomy": "act_with_approval"}),
            ),
        ))
        .unwrap();
    spool
        .publish(&event(
            EventType::BridgeMessage,
            2,
            envelope(
                grant,
                "approval.grant",
                "T-801",
                "user",
                "claude",
                Some(request),
                json!({"message_id": request, "task_id": "T-801"}),
            ),
        ))
        .unwrap();
    spool
        .publish(&event(
            EventType::BridgeReceipt,
            3,
            json!({"message_id": request, "agent": "claude", "read_at": "2026-12-19T09:00:30Z"}),
        ))
        .unwrap();

    for _ in 0..3 {
        ax_usage::offline::sync_for(&root, db.pool(), Trigger::Manual).await;
    }

    let pool = ax_usage::open_pool().await.unwrap();
    let request_row = store::get(&pool, request)
        .await
        .unwrap()
        .expect("request imported");
    assert_eq!(request_row.origin, "import");
    assert!(
        store::exists(&pool, reply).await.unwrap(),
        "the reply waited and came in"
    );
    assert!(
        !store::exists(&pool, grant).await.unwrap(),
        "an offline approval is refused"
    );
    let messages = store::list(
        &pool,
        &store::Query {
            since: None,
            thread: Some("T-801".into()),
            limit: Some(50),
        },
    )
    .await
    .unwrap();
    assert_eq!(messages.len(), 2, "each event once");
    let receipts = store::receipts(&pool, Some(request)).await.unwrap();
    assert_eq!(receipts.len(), 1);
    let task = ops::task_states(&pool)
        .await
        .unwrap()
        .into_iter()
        .find(|t| t["taskId"] == "T-801")
        .unwrap();
    assert_eq!(task["approval"], "needed");
}

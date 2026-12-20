//! ax.bridge v2 phase 2: who may write which origin, AX Admin decisions,
//! push and pull, durable tasks and attachment clean-up.

use serde_json::{json, Value};
use sqlx::SqlitePool;

use super::ops::{self, Identity};
use super::remote::{self, Transport};
use super::store::{self, Origin, Writer};
use super::{admin, attachments_dir};
use crate::store::{open_pool, open_pool_at, UsageDbEnv};

fn who(name: &str) -> Identity {
    Identity {
        names: vec![name.to_string()],
        host: None,
        session: None,
    }
}

async fn send(pool: &SqlitePool, from: &str, args: Value) -> Value {
    ops::run(pool, "send", &args, &who(from), None)
        .await
        .unwrap_or_else(|e| panic!("send {args}: {e}"))
}

fn approval_request(to: &str, title: &str) -> Value {
    json!({
        "to": to, "type": "task.request", "requiresApproval": true,
        "payload": {"title": title, "goal": "g", "acceptance_criteria": ["done"], "autonomy": "act_with_approval"}
    })
}

async fn task(pool: &SqlitePool, id: &str) -> Value {
    ops::task_states(pool)
        .await
        .unwrap()
        .into_iter()
        .find(|t| t["taskId"] == id)
        .unwrap_or_else(|| panic!("no task {id}"))
}

fn grant(request: &str, thread: &str) -> Value {
    json!({
        "protocol": "ax.bridge", "schema_version": 1,
        "message_id": super::new_message_id("user"),
        "thread_id": thread, "created_at": store::now_rfc3339(),
        "from": {"agent": "user"}, "to": {"agent": "claude"},
        "type": "approval.grant", "payload": {"message_id": request, "decided_by": "someone"}
    })
}

#[tokio::test]
async fn each_writer_writes_only_its_own_origins() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    assert!(Writer::Agent.allows(Origin::Local) && Writer::Agent.allows(Origin::Import));
    assert!(!Writer::Agent.allows(Origin::Remote));
    assert!(Writer::Admin.allows(Origin::Local));
    assert!(!Writer::Admin.allows(Origin::Import) && !Writer::Admin.allows(Origin::Remote));
    assert!(Writer::Transfer.allows(Origin::Import) && Writer::Transfer.allows(Origin::Remote));
    assert!(!Writer::Transfer.allows(Origin::Local));

    let sent = send(&pool, "copilot", approval_request("claude", "Needs a yes")).await;
    let id = sent["messageId"].as_str().unwrap();
    let thread = sent["threadId"].as_str().unwrap();
    // A transfer can never pose as a local write, so it can never count.
    let err = store::insert_message(&pool, grant(id, thread), Origin::Local, Writer::Transfer)
        .await
        .unwrap_err();
    assert!(err.contains("cannot be stored with origin"), "{err}");
    let err = store::insert_message(&pool, grant(id, thread), Origin::Import, Writer::Admin)
        .await
        .unwrap_err();
    assert!(err.contains("cannot be stored with origin"), "{err}");
    // A transferred approval is kept and shown, never counted.
    let stored = store::insert_message(&pool, grant(id, thread), Origin::Remote, Writer::Transfer)
        .await
        .unwrap();
    assert!(!store::counts_as_user(&stored));
    let t = task(&pool, sent["taskId"].as_str().unwrap()).await;
    assert_eq!(t["approval"], "granted (remote)");
    assert_eq!(t["approvalCounts"], false);
}

#[tokio::test]
async fn ax_admin_decides_once_with_who_and_when() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let plain = send(&pool, "copilot", json!({
        "to": "claude", "type": "task.request",
        "payload": {"title": "No approval", "goal": "g", "acceptance_criteria": ["d"], "autonomy": "propose"}
    }))
    .await;
    let err = admin::run(
        &pool,
        "approve",
        &json!({"message": plain["taskId"]}),
        "oauth:gary",
    )
    .await
    .unwrap_err();
    assert!(err.contains("approval"), "{err}");

    let sent = send(&pool, "copilot", approval_request("claude", "Delete it")).await;
    let task_id = sent["taskId"].as_str().unwrap().to_string();
    let err = admin::run(&pool, "deny", &json!({"message": task_id}), "oauth:gary")
        .await
        .unwrap_err();
    assert!(err.contains("reason"), "{err}");
    let overview = admin::run(&pool, "overview", &json!({}), "oauth:gary")
        .await
        .unwrap();
    assert_eq!(overview["pending"].as_array().unwrap().len(), 1);

    let done = admin::run(
        &pool,
        "approve",
        &json!({"message": task_id, "note": "go"}),
        "oauth:gary",
    )
    .await
    .unwrap();
    assert_eq!(done["countsAsUser"], true);
    let t = task(&pool, &task_id).await;
    assert_eq!(t["approval"], "granted");
    assert_eq!(t["approvalBy"], "oauth:gary");
    assert!(t["approvalAt"].is_string());
    let again = admin::run(
        &pool,
        "deny",
        &json!({"message": task_id, "reason": "no"}),
        "oauth:gary",
    )
    .await;
    assert!(again.unwrap_err().contains("never changed"));

    // A move needs a known state, and is written as the admin.
    assert!(admin::run(
        &pool,
        "move",
        &json!({"task": task_id, "state": "sideways"}),
        "oauth:gary"
    )
    .await
    .is_err());
    admin::run(
        &pool,
        "move",
        &json!({"task": task_id, "state": "done", "reason": "shipped"}),
        "oauth:gary",
    )
    .await
    .unwrap();
    assert_eq!(task(&pool, &task_id).await["state"], "done");
    let overview = admin::run(&pool, "overview", &json!({}), "oauth:gary")
        .await
        .unwrap();
    assert_eq!(overview["pending"].as_array().unwrap().len(), 0);
    let decisions = overview["decisions"].as_array().unwrap();
    assert_eq!(decisions.len(), 2);
    assert!(decisions
        .iter()
        .all(|d| d["decidedBy"] == "oauth:gary" && d["countsAsUser"] == true));
}

/// A server in the same process: `serve` on a second database.
struct Loopback {
    server: SqlitePool,
    calls: usize,
}

impl Transport for Loopback {
    fn label(&self) -> String {
        "loopback".into()
    }
    async fn call(&mut self, args: Value) -> Result<Value, String> {
        self.calls += 1;
        let action = args["action"].as_str().unwrap_or("").to_string();
        remote::serve(&self.server, &action, &args).await
    }
}

#[tokio::test]
async fn push_and_pull_move_only_what_is_new_and_mark_it_remote() {
    let env = UsageDbEnv::new().await;
    let here = open_pool().await.unwrap();
    let server = open_pool_at(&env.db().with_file_name("server.db"))
        .await
        .unwrap();
    let there = open_pool_at(&env.db().with_file_name("there.db"))
        .await
        .unwrap();

    let a = send(&here, "copilot", approval_request("claude", "One")).await;
    let id = a["messageId"].as_str().unwrap().to_string();
    // A forged local approval cannot be pushed as one: on the server it is remote.
    store::insert_message(
        &here,
        grant(&id, a["threadId"].as_str().unwrap()),
        Origin::Local,
        Writer::Admin,
    )
    .await
    .unwrap();
    ops::run(
        &here,
        "ack",
        &json!({"messages": [id]}),
        &who("claude"),
        None,
    )
    .await
    .unwrap();

    let mut link = Loopback {
        server: server.clone(),
        calls: 0,
    };
    let pushed = remote::push(&here, &mut link).await.unwrap();
    assert_eq!(pushed["messages"]["stored"], 2, "{pushed}");
    assert_eq!(pushed["receipts"]["stored"], 1, "{pushed}");
    let on_server = store::get(&server, &id).await.unwrap().unwrap();
    assert_eq!(on_server.origin, "remote");
    let t = task(&server, a["taskId"].as_str().unwrap()).await;
    assert_eq!(
        t["approvalCounts"], false,
        "a pushed approval never counts on the server"
    );
    // Nothing new: nothing sent.
    let again = remote::push(&here, &mut link).await.unwrap();
    assert_eq!(again["messages"]["stored"], 0);
    assert_eq!(again["messages"]["known"], 0);

    let mut far = Loopback {
        server: server.clone(),
        calls: 0,
    };
    let pulled = remote::pull(&there, &mut far).await.unwrap();
    assert_eq!(pulled["messages"]["stored"], 2, "{pulled}");
    assert_eq!(pulled["receipts"]["stored"], 1, "{pulled}");
    let t = task(&there, a["taskId"].as_str().unwrap()).await;
    assert_eq!(t["approval"], "granted (remote)");
    let pulled = remote::pull(&there, &mut far).await.unwrap();
    assert_eq!(pulled["messages"]["stored"], 0);
    let cursor = store::cursor(&there, "loopback").await.unwrap();
    assert!(cursor.pulled_seq >= 2);
    // Pushing the pulled copies back changes nothing: message ids are the key.
    let back = remote::push(&there, &mut far).await.unwrap();
    assert_eq!(back["messages"]["stored"], 0, "{back}");
    assert_eq!(
        store::list(&server, &store::Query::default())
            .await
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn an_accepted_task_becomes_a_durable_task_in_the_agents_session() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(project.path().join(".ax")).unwrap();
    let root = project.path();
    let request = ops::run(
        &pool,
        "send",
        &json!({"to": "claude", "type": "task.request",
            "payload": {"title": "Fix it", "goal": "g", "acceptance_criteria": ["d"], "autonomy": "propose"}}),
        &who("copilot").in_session(Some("axs_copilot")),
        Some(root),
    )
    .await
    .unwrap();
    let task_id = request["taskId"].as_str().unwrap().to_string();
    let thread = request["threadId"].as_str().unwrap().to_string();
    let claude = who("claude").in_session(Some("axs_claude"));
    let accept = ops::run(
        &pool,
        "send",
        &json!({"to": "copilot", "type": "task.accept", "thread": thread,
        "inReplyTo": request["messageId"], "payload": {"task_id": task_id}}),
        &claude,
        Some(root),
    )
    .await
    .unwrap();
    assert_eq!(accept["session"], "axs_claude");
    let durable = accept["durableTask"]["durableTask"]
        .as_str()
        .unwrap_or_else(|| panic!("{accept}"))
        .to_string();
    assert!(durable.starts_with("tsk_"), "{durable}");
    ops::run(
        &pool,
        "send",
        &json!({"to": "copilot", "type": "task.progress", "thread": thread,
        "payload": {"task_id": task_id, "summary": "half", "percent": 50}}),
        &claude,
        Some(root),
    )
    .await
    .unwrap();
    ops::run(&pool, "send", &json!({"to": "copilot", "type": "task.result", "thread": thread,
        "payload": {"task_id": task_id, "status": "done", "summary": "fixed", "evidence": ["cargo test"]}}), &claude, Some(root))
        .await
        .unwrap();
    let link = store::task_link(&pool, &task_id, "claude")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(link.durable_task, durable);
    assert_eq!(link.state, "finished");
    let resumed = crate::durable::durable_project_apply(
        root,
        "axs_claude",
        &json!({"action": "task_resume", "task": durable}),
    )
    .await;
    assert!(
        resumed.unwrap_err().contains("finished"),
        "the durable task is finished"
    );
    let sessions = store::thread_sessions(&pool, Some(&thread)).await.unwrap();
    let ids: Vec<&str> = sessions.iter().map(|s| s.session_id.as_str()).collect();
    assert!(
        ids.contains(&"axs_copilot") && ids.contains(&"axs_claude"),
        "{ids:?}"
    );
    // Without a session nothing durable is started.
    let other = send(&pool, "copilot", json!({"to": "claude", "type": "task.request",
        "payload": {"title": "Two", "goal": "g", "acceptance_criteria": ["d"], "autonomy": "propose"}})).await;
    let plain = ops::run(
        &pool,
        "send",
        &json!({"to": "copilot", "type": "task.accept", "thread": other["threadId"],
        "payload": {"task_id": other["taskId"]}}),
        &who("claude"),
        Some(root),
    )
    .await
    .unwrap();
    assert!(plain["durableTask"].is_null(), "{plain}");
}

#[tokio::test]
async fn a_rejected_message_leaves_no_attachment_behind() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("log.txt");
    std::fs::write(&file, b"evidence").unwrap();
    let err = ops::run(
        &pool,
        "send",
        &json!({"to": "claude", "type": "context.share", "payload": {"summary": "s"},
            "attachments": [file.display().to_string(), dir.path().join("missing.txt").display().to_string()]}),
        &who("copilot"),
        None,
    )
    .await
    .unwrap_err();
    assert!(!err.is_empty());
    let left: Vec<_> = std::fs::read_dir(attachments_dir())
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "orphans: {left:?}");
}

/// The user's word is written in one place: `admin.rs`, reached only through
/// the remote server's admin tool. No CLI, MCP, import or transfer path
/// names `Writer::Admin`.
#[test]
fn only_the_admin_module_writes_as_the_admin() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    let mut stack: Vec<std::path::PathBuf> =
        ["ax-usage", "ax-mcp", "ax-cli", "ax-admin", "ax-offline"]
            .iter()
            .map(|c| crates.join(c).join("src"))
            .collect();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path.file_name().unwrap().to_string_lossy().to_string();
                if name.starts_with("tests") || name == "store.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let code = text.lines().any(|l| {
                    let l = l.trim_start();
                    !l.starts_with("//") && l.contains("Writer::Admin")
                });
                if code {
                    found.push(
                        path.strip_prefix(&crates)
                            .unwrap()
                            .components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                            .join("/"),
                    );
                }
            }
        }
    }
    assert_eq!(found, vec!["ax-usage/src/bridge/admin.rs".to_string()]);
}

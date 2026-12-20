//! Store, validation, refusals, the preflight block and the v1 round trip.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::ops::{self, Identity};
use super::store::{self, Origin, Writer};
use crate::store::{open_pool, UsageDbEnv};

fn who(name: &str) -> Identity {
    Identity {
        names: vec![name.to_string()],
        host: None,
        session: None,
    }
}

async fn send(pool: &sqlx::SqlitePool, from: &str, args: Value) -> Value {
    ops::run(pool, "send", &args, &who(from), None)
        .await
        .unwrap_or_else(|e| panic!("send {args}: {e}"))
}

fn request(to: &str, title: &str) -> Value {
    json!({
        "to": to,
        "type": "task.request",
        "priority": "P2",
        "payload": {
            "title": title,
            "goal": "g",
            "acceptance_criteria": ["done"],
            "autonomy": "propose"
        }
    })
}

#[tokio::test]
async fn send_inbox_read_and_ack_keep_order_and_receipts() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let a = send(&pool, "copilot", request("claude", "First")).await;
    let b = send(&pool, "copilot", request("claude", "Second")).await;
    assert_eq!(a["taskId"], "T-001");
    assert_eq!(b["taskId"], "T-002");
    assert_eq!(a["threadId"], "T-001");
    assert!(b["seq"].as_i64() > a["seq"].as_i64());
    let mut urgent = json!({"to": "any", "type": "context.share", "thread": "news",
        "priority": "P1", "payload": {"summary": "Heads up"}});
    urgent["inReplyTo"] = a["messageId"].clone();
    send(&pool, "user", urgent).await;

    let inbox = ops::run(&pool, "inbox", &json!({}), &who("claude"), None)
        .await
        .unwrap();
    assert_eq!(inbox["unread"], 3);
    assert_eq!(inbox["messages"][0]["priority"], "P1", "P1 first");
    assert_eq!(inbox["messages"][1]["title"], "First");
    // The sender of a message to `any` does not get it.
    let mine = ops::run(&pool, "inbox", &json!({}), &who("user"), None)
        .await
        .unwrap();
    assert_eq!(mine["unread"], 0);

    let read = ops::run(&pool, "read", &json!({}), &who("claude"), None)
        .await
        .unwrap();
    assert_eq!(read["message"]["type"], "context.share");
    assert_eq!(read["receipt"]["new"], true);
    let again = ops::run(
        &pool,
        "read",
        &json!({"message": format!("#{}", read["seq"])}),
        &who("claude"),
        None,
    )
    .await
    .unwrap();
    assert_eq!(again["receipt"]["new"], false);

    let ack = ops::run(&pool, "ack", &json!({"all": true}), &who("claude"), None)
        .await
        .unwrap();
    assert_eq!(ack["acknowledged"].as_array().unwrap().len(), 2);
    let inbox = ops::run(&pool, "inbox", &json!({}), &who("claude"), None)
        .await
        .unwrap();
    assert_eq!(inbox["unread"], 0);
    assert!(inbox["text"].as_str().unwrap().contains("No unread"));

    let thread = ops::run(
        &pool,
        "thread",
        &json!({"thread": "T-001"}),
        &who("x"),
        None,
    )
    .await
    .unwrap();
    assert_eq!(thread["messages"][0]["readBy"], json!(["claude"]));
}

#[tokio::test]
async fn approvals_and_task_moves_are_refused_to_agents_only() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let req = send(&pool, "copilot", request("claude", "Needs a yes")).await;
    for kind in ["approval.grant", "approval.deny", "task.move"] {
        let err = ops::run(
            &pool,
            "send",
            &json!({"to": "copilot", "type": kind, "thread": "T-001",
                "payload": {"message_id": req["messageId"], "task_id": "T-001", "state": "done", "reason": "r"}}),
            &who("user"),
            None,
        )
        .await
        .unwrap_err();
        assert!(err.contains("only AX Admin writes approvals"), "{err}");
    }
    let grant = |id: &str| {
        json!({
            "protocol": "ax.bridge", "schema_version": 1,
            "message_id": super::new_message_id("user"),
            "thread_id": "T-001", "created_at": store::now_rfc3339(),
            "from": {"agent": "user"}, "to": {"agent": "copilot"},
            "type": "approval.grant", "payload": {"message_id": id, "task_id": "T-001"}
        })
    };
    let id = req["messageId"].as_str().unwrap();
    let err = store::insert_message(&pool, grant(id), Origin::Local, Writer::Agent)
        .await
        .unwrap_err();
    assert!(err.contains("only AX Admin writes approvals"));
    // The internal path AX Admin uses.
    store::insert_message(&pool, grant(id), Origin::Local, Writer::Admin)
        .await
        .unwrap();
    let tasks = ops::task_states(&pool).await.unwrap();
    assert_eq!(tasks[0]["approval"], "granted");
    // Even AX Admin cannot approve a message that does not exist.
    let err = store::insert_message(
        &pool,
        grant("copilot-20990101T000000Z-zzzz"),
        Origin::Local,
        Writer::Admin,
    )
    .await
    .unwrap_err();
    assert!(err.contains("approval for unknown message"), "{err}");
}

#[tokio::test]
async fn messages_and_receipts_are_append_only() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let sent = send(&pool, "claude", request("copilot", "x")).await;
    ops::run(
        &pool,
        "ack",
        &json!({"messages": [sent["messageId"]]}),
        &who("copilot"),
        None,
    )
    .await
    .unwrap();
    for sql in [
        "UPDATE ax_bridge_message SET type = 'hello'",
        "DELETE FROM ax_bridge_message",
        "UPDATE ax_bridge_receipt SET agent = 'x'",
        "DELETE FROM ax_bridge_receipt",
    ] {
        let err = sqlx::query(sql).execute(&pool).await.unwrap_err();
        assert!(err.to_string().contains("append-only"), "{sql}: {err}");
    }
}

#[tokio::test]
async fn invalid_messages_are_refused_before_anything_is_written() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("log.txt");
    std::fs::write(&file, "evidence").unwrap();
    let mut bad = request("claude", "x");
    bad["priority"] = json!("P7");
    bad["attachments"] = json!([{"file": file}]);
    let err = ops::run(&pool, "send", &bad, &who("copilot"), None)
        .await
        .unwrap_err();
    assert!(err.contains("priority"), "{err}");
    assert_eq!(store::last_seq(&pool).await.unwrap(), 0);
    assert!(!super::attachments_dir().exists());

    let err = ops::run(
        &pool,
        "send",
        &request("claude", "x"),
        &Identity::default(),
        None,
    )
    .await
    .unwrap_err();
    assert!(err.contains("no agent"), "{err}");
    let err = ops::run(&pool, "send", &request("claude", "x"), &who("9"), None)
        .await
        .unwrap_err();
    assert!(err.contains("no agent"), "{err}");
    let err = ops::run(
        &pool,
        "send",
        &json!({"to": "claude", "type": "task.cancel", "payload": {"reason": "s"}}),
        &who("copilot"),
        None,
    )
    .await
    .unwrap_err();
    assert!(err.contains("needs a thread"), "{err}");

    // A valid one with an attachment keeps the file with its checksum.
    let mut good = request("claude", "with a file");
    good["attachments"] = json!([{"file": file, "description": "the log"}]);
    let sent = send(&pool, "copilot", good).await;
    let read = ops::run(
        &pool,
        "read",
        &json!({"message": sent["messageId"]}),
        &who("claude"),
        None,
    )
    .await
    .unwrap();
    let att = &read["attachments"][0];
    assert_eq!(att["media_type"], "text/plain");
    assert_eq!(
        std::fs::read_to_string(att["file"].as_str().unwrap()).unwrap(),
        "evidence"
    );
}

#[tokio::test]
async fn findings_follow_their_status_messages() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    send(
        &pool,
        "copilot",
        json!({"to": "claude", "type": "finding.report", "priority": "P1",
            "payload": {"finding_id": "F-003", "title": "Savings show zero", "severity": "high", "summary": "s"}}),
    )
    .await;
    send(
        &pool,
        "claude",
        json!({"to": "copilot", "type": "finding.status",
            "payload": {"finding_id": "F-003", "state": "fixed", "pull_request": "#700"}}),
    )
    .await;
    send(
        &pool,
        "claude",
        json!({"to": "copilot", "type": "finding.status",
            "payload": {"finding_id": "F-003", "state": "released", "version": "2026.13.8"}}),
    )
    .await;
    let out = ops::run(&pool, "findings", &json!({}), &who("x"), None)
        .await
        .unwrap();
    let f = &out["findings"][0];
    assert_eq!(f["findingId"], "F-003");
    assert_eq!(f["state"], "released");
    assert_eq!(f["version"], "2026.13.8");
    assert_eq!(f["severity"], "high");
    let err = ops::run(
        &pool,
        "send",
        &json!({"to": "copilot", "type": "finding.status",
            "payload": {"finding_id": "F-003", "state": "shipped"}}),
        &who("claude"),
        None,
    )
    .await
    .unwrap_err();
    assert!(err.contains("payload.state must be triaged"), "{err}");
}

#[tokio::test]
async fn the_preflight_inbox_block_is_short_p1_first_and_absent_when_read() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    assert!(ops::inbox_block(&pool, "claude").await.is_none());
    for i in 0..8 {
        send(
            &pool,
            "copilot",
            request("claude", &format!("Task {i} {}", "word ".repeat(30))),
        )
        .await;
    }
    send(
        &pool,
        "user",
        json!({"to": "claude", "type": "question.ask", "thread": "q", "priority": "P1",
            "payload": {"question": "Urgent?"}}),
    )
    .await;
    let block = ops::inbox_block(&pool, "claude").await.unwrap();
    let lines: Vec<&str> = block.lines().collect();
    assert_eq!(lines[0], "<ax_inbox agent=\"claude\" unread=\"9\">");
    assert!(
        lines[1].starts_with("P1 question.ask q from user: Urgent?"),
        "{block}"
    );
    assert_eq!(lines[lines.len() - 2], "ax bridge inbox for all");
    assert_eq!(lines[lines.len() - 1], "</ax_inbox>");
    let message_lines = lines.len() - 3;
    assert!((1..=ops::INBOX_LINES).contains(&message_lines), "{block}");
    assert!(
        block.chars().count() <= ops::INBOX_CHARS,
        "{} chars",
        block.chars().count()
    );
    ops::run(&pool, "ack", &json!({"all": true}), &who("claude"), None)
        .await
        .unwrap();
    assert!(ops::inbox_block(&pool, "claude").await.is_none());
}

#[tokio::test]
async fn agents_json_maps_client_names_to_agents() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    store::upsert_agent(
        &pool,
        &json!({"id": "copilot", "ax_agent": "Visual Studio Code"}),
    )
    .await
    .unwrap();
    store::upsert_agent(&pool, &json!({"id": "claude"}))
        .await
        .unwrap();
    let mcp = Identity::mcp(Some("Visual Studio Code"));
    assert_eq!(
        mcp.resolve(&pool).await.unwrap().as_deref(),
        Some("copilot")
    );
    let code = Identity::mcp(Some("claude-code"));
    assert_eq!(
        code.resolve(&pool).await.unwrap().as_deref(),
        Some("claude")
    );
    let err = ops::run(&pool, "send", &request("nobody", "x"), &who("claude"), None)
        .await
        .unwrap_err();
    assert!(err.contains("not registered"), "{err}");
}

// ---- v1 folder round trip ----

fn sha(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(bytes))
}

fn write(path: &Path, value: &Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(value).unwrap()).unwrap();
}

/// A small v1 bridge root: three agents, a task thread with an attachment,
/// a reply, a user approval, receipts, and one message to `any`.
fn v1_fixture(root: &Path) {
    let mb = root.join("mailbox");
    write(
        &mb.join("agents.json"),
        &json!({"protocol": "ax.bridge.agents", "schema_version": 1, "agents": [
            {"id": "copilot", "name": "Copilot", "ax_agent": "Visual Studio Code"},
            {"id": "claude", "name": "Claude"},
            {"id": "user", "name": "Owner"}]}),
    );
    let png = b"\x89PNG fake screenshot";
    let att_dir = mb.join("attachments/copilot-20261214T150530Z-t001");
    std::fs::create_dir_all(&att_dir).unwrap();
    std::fs::write(att_dir.join("shot.png"), png).unwrap();
    let base = |id: &str, seq: u64, at: &str, from: &str, to: &str, kind: &str, payload: Value| {
        json!({"protocol": "ax.bridge", "schema_version": 1, "message_id": id,
            "thread_id": "T-001", "sequence": seq, "created_at": at,
            "from": {"agent": from, "host": "h"}, "to": {"agent": to}, "type": kind,
            "priority": "P2", "payload": payload})
    };
    let mut req = base(
        "copilot-20261214T150530Z-t001",
        1,
        "2026-12-14T15:05:30Z",
        "copilot",
        "claude",
        "task.request",
        json!({"task_id": "T-001", "title": "Fix it", "goal": "g",
            "acceptance_criteria": ["a"], "autonomy": "act_with_approval"}),
    );
    req["attachments"] = json!([{"path": "mailbox/attachments/copilot-20261214T150530Z-t001/shot.png",
        "sha256": sha(png), "media_type": "image/png"}]);
    req["references"] =
        json!({"findings": ["F-001"], "session_links": [{"id": "abc", "link": "vscode://x/abc"}]});
    req["expires_at"] = "2026-12-31T00:00:00Z".into();
    req["project"] = json!({"root": "C:\\dev\\site", "ax_project_id": "p1"});
    let mut accept = base(
        "claude-20261214T160000Z-acc1",
        0,
        "2026-12-14T16:00:00Z",
        "claude",
        "copilot",
        "task.accept",
        json!({"task_id": "T-001"}),
    );
    accept["in_reply_to"] = json!("copilot-20261214T150530Z-t001");
    let grant = base(
        "user-20261214T155000Z-ok01",
        0,
        "2026-12-14T15:50:00Z",
        "user",
        "claude",
        "approval.grant",
        json!({"message_id": "copilot-20261214T150530Z-t001", "task_id": "T-001"}),
    );
    let mut hello = base(
        "copilot-20261214T140000Z-h3l0",
        0,
        "2026-12-14T14:00:00Z",
        "copilot",
        "any",
        "hello",
        json!({"capabilities": ["cli"], "limits": ["no mcp"]}),
    );
    hello["thread_id"] = json!("hello");
    for m in [&req, &accept, &grant, &hello] {
        write(
            &mb.join("messages")
                .join(format!("{}.json", m["message_id"].as_str().unwrap())),
            m,
        );
    }
    for (id, agent) in [
        ("copilot-20261214T150530Z-t001", "claude"),
        ("copilot-20261214T140000Z-h3l0", "claude"),
        ("claude-20261214T160000Z-acc1", "copilot"),
    ] {
        write(
            &mb.join("receipts").join(format!("{id}.{agent}.json")),
            &json!({"protocol": "ax.bridge.receipt", "schema_version": 1, "message_id": id,
                "agent": agent, "read_at": "2026-12-14T17:00:00Z", "note": "ok"}),
        );
    }
    // What the v1 validator reads besides the mailbox.
    for (name, text) in [
        (
            "message-v1.schema.json",
            include_str!("schemas/message-v1.schema.json"),
        ),
        (
            "receipt-v1.schema.json",
            include_str!("schemas/receipt-v1.schema.json"),
        ),
    ] {
        std::fs::create_dir_all(root.join("protocol/schemas")).unwrap();
        std::fs::write(root.join("protocol/schemas").join(name), text).unwrap();
    }
    write(
        &root.join("findings/findings.json"),
        &json!({"findings": []}),
    );
    // A file that is being written: readers ignore it.
    std::fs::write(
        mb.join("messages/claude-20261214T170000Z-wip1.json.tmp"),
        "{",
    )
    .unwrap();
}

fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            (
                e.path().strip_prefix(root).unwrap().display().to_string(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

/// The node v1 validator, when the test run names it.
fn v1_validator() -> Option<PathBuf> {
    std::env::var_os("AX_BRIDGE_V1_VALIDATOR").map(PathBuf::from)
}

fn run_v1_validator(root: &Path) {
    if let Some(script) = v1_validator() {
        let out = std::process::Command::new("node")
            .arg(&script)
            .arg(root)
            .output()
            .expect("node");
        assert!(
            out.status.success(),
            "v1 validator on {}:\n{}{}",
            root.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Re-reads an export with the Rust checks the v1 validator makes.
fn check_export(root: &Path) -> usize {
    let mut n = 0;
    for e in std::fs::read_dir(root.join("mailbox/messages")).unwrap() {
        let path = e.unwrap().path();
        let m: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let errors = super::validate::check_message(&m, super::validate::Sequence::Required, None);
        assert!(errors.is_empty(), "{}: {errors:?}", path.display());
        n += 1;
    }
    n
}

#[tokio::test]
async fn a_v1_folder_imports_exports_and_imports_again_without_loss() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let src = tempfile::tempdir().unwrap();
    v1_fixture(src.path());
    run_v1_validator(src.path());
    let before = tree(src.path());

    let out = super::folder::import(&pool, src.path()).await.unwrap();
    assert_eq!(out["messages"]["imported"], 4, "{out}");
    assert_eq!(out["receipts"]["imported"], 3, "{out}");
    assert_eq!(out["attachments"], 1);
    assert_eq!(out["rejected"], json!([]), "{out}");
    assert_eq!(tree(src.path()), before, "the source is never changed");
    // The approval sorts before the accept that replies to the request.
    let again = super::folder::import(&pool, src.path()).await.unwrap();
    assert_eq!(again["messages"]["skipped"], 4);
    assert_eq!(again["messages"]["imported"], 0);
    let tasks = ops::task_states(&pool).await.unwrap();
    assert_eq!(tasks[0]["state"], "accepted");
    assert_eq!(tasks[0]["approval"], "granted (import)");
    let mcp = Identity::mcp(Some("visual studio code"));
    assert_eq!(
        mcp.resolve(&pool).await.unwrap().as_deref(),
        Some("copilot")
    );

    // Export as a folder and as a zip; both validate and match the source.
    let out_dir = tempfile::tempdir().unwrap();
    let folder = out_dir.path().join("bridge");
    let exported = ops::run(
        &pool,
        "export",
        &json!({"target": folder}),
        &Identity::default(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(exported["messages"], 4);
    assert_eq!(exported["receipts"], 3);
    assert_eq!(check_export(&folder), 4);
    run_v1_validator(&folder);
    let schema =
        std::fs::read_to_string(folder.join("protocol/schemas/message-v1.schema.json")).unwrap();
    assert_eq!(schema, include_str!("schemas/message-v1.schema.json"));
    for (rel, bytes) in &before {
        if rel.contains("/messages/") && rel.ends_with(".json") {
            let a: Value = serde_json::from_slice(bytes).unwrap();
            let b: Value =
                serde_json::from_slice(&std::fs::read(folder.join(rel)).unwrap()).unwrap();
            assert_eq!(a, b, "{rel} round trip");
        }
        if rel.contains("/attachments/") {
            assert_eq!(&std::fs::read(folder.join(rel)).unwrap(), bytes);
        }
    }
    let zip = out_dir.path().join("bridge.zip");
    ops::run(
        &pool,
        "export",
        &json!({"target": zip}),
        &Identity::default(),
        None,
    )
    .await
    .unwrap();
    let err = ops::run(
        &pool,
        "export",
        &json!({"target": folder}),
        &Identity::default(),
        None,
    )
    .await
    .unwrap_err();
    assert!(err.contains("not empty"), "{err}");

    // A thread export carries the messages it points at.
    let part = out_dir.path().join("part");
    let out = ops::run(
        &pool,
        "export",
        &json!({"target": part, "since": 3}),
        &Identity::default(),
        None,
    )
    .await
    .unwrap();
    assert!(out["messages"].as_i64().unwrap() >= 2, "{out}");
    check_export(&part);
    run_v1_validator(&part);

    // Into a fresh store from the zip: the same messages and receipts.
    drop(pool);
    drop(_env);
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let out = super::folder::import(&pool, &zip).await.unwrap();
    assert_eq!(out["messages"]["imported"], 4, "{out}");
    assert_eq!(out["receipts"]["imported"], 3, "{out}");
    assert_eq!(out["attachments"], 1);
}

#[tokio::test]
async fn an_import_rejects_invalid_files_and_reports_them() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let src = tempfile::tempdir().unwrap();
    v1_fixture(src.path());
    let mb = src.path().join("mailbox");
    // A bad checksum, an approval from an agent, and a receipt for nothing.
    let path = mb.join("messages/copilot-20261214T150530Z-t001.json");
    let mut m: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    m["attachments"][0]["sha256"] = json!("0".repeat(64));
    write(&path, &m);
    let path = mb.join("messages/user-20261214T155000Z-ok01.json");
    let mut grant: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    grant["from"]["agent"] = json!("claude");
    write(&path, &grant);
    write(
        &mb.join("receipts/nothing-20261214T150530Z-0000.claude.json"),
        &json!({"protocol": "ax.bridge.receipt", "schema_version": 1,
            "message_id": "nothing-20261214T150530Z-0000", "agent": "claude",
            "read_at": "2026-12-14T17:00:00Z"}),
    );
    // A bare mailbox folder is read too.
    let out = super::folder::import(&pool, &mb).await.unwrap();
    let text = out["text"].as_str().unwrap();
    assert!(text.contains("attachment checksum differs"), "{text}");
    assert!(
        text.contains("approval.grant may only come from the user"),
        "{text}"
    );
    assert!(text.contains("does not exist"), "{text}");
    // The accept replies to the rejected request: rejected as well.
    assert_eq!(out["messages"]["imported"], 1, "{out}");
    assert_eq!(out["layout"], "v1 mailbox");
}

/// The owner's own v1 mailbox, when the test run names a copy of it:
/// `AX_BRIDGE_V1_FIXTURE=<bridge root>`. Imported from a copy, exported,
/// checked by the v1 validator when `AX_BRIDGE_V1_VALIDATOR` is set.
#[tokio::test]
async fn a_real_v1_mailbox_round_trips_when_one_is_given() {
    let Some(real) = std::env::var_os("AX_BRIDGE_V1_FIXTURE").map(PathBuf::from) else {
        return;
    };
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let copy = tempfile::tempdir().unwrap();
    for e in walkdir::WalkDir::new(real.join("mailbox"))
        .into_iter()
        .filter_map(Result::ok)
    {
        let rel = e.path().strip_prefix(&real).unwrap();
        let to = copy.path().join(rel);
        if e.file_type().is_dir() {
            std::fs::create_dir_all(&to).unwrap();
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
    let before = tree(copy.path());
    let out = super::folder::import(&pool, copy.path()).await.unwrap();
    assert_eq!(out["rejected"], json!([]), "{}", out["text"]);
    assert_eq!(tree(copy.path()), before);
    let found = out["messages"]["found"].as_u64().unwrap();
    assert_eq!(out["messages"]["imported"].as_u64().unwrap(), found);
    let target = tempfile::tempdir().unwrap();
    let export = target.path().join("export");
    let done = ops::run(
        &pool,
        "export",
        &json!({"target": export}),
        &Identity::default(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(done["messages"].as_u64().unwrap(), found);
    assert_eq!(done["receipts"], out["receipts"]["found"]);
    check_export(&export);
    run_v1_validator(&export);
    println!("{}\n{}", out["text"], done["text"]);
}

#[tokio::test]
async fn a_task_step_needs_the_request_of_its_task() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    // An accept for a task nobody requested is refused, and nothing is written.
    let orphan = json!({"to": "claude", "type": "task.accept",
        "payload": {"task_id": "T-900", "plan": "p"}});
    let err = ops::run(&pool, "send", &orphan, &who("copilot"), None)
        .await
        .unwrap_err();
    assert!(err.contains("no task.request"), "{err}");
    let tasks = ops::task_states(&pool).await.unwrap();
    assert!(tasks.is_empty(), "{tasks:?}");

    // Once the request is there, the same steps go through.
    let req = send(&pool, "claude", request("copilot", "Real")).await;
    let task = req["taskId"].as_str().unwrap();
    send(
        &pool,
        "copilot",
        json!({"to": "claude", "type": "task.accept",
        "payload": {"task_id": task, "plan": "p"}}),
    )
    .await;
    send(
        &pool,
        "copilot",
        json!({"to": "claude", "type": "task.progress",
        "thread": task, "payload": {"task_id": task, "summary": "half"}}),
    )
    .await;
    let tasks = ops::task_states(&pool).await.unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["state"], "in-progress");
}

#[tokio::test]
async fn a_question_without_a_thread_opens_its_own() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    let asked = send(
        &pool,
        "copilot",
        json!({"to": "claude", "type": "question.ask",
        "payload": {"question": "Which port?"}}),
    )
    .await;
    assert_eq!(asked["threadId"], asked["messageId"]);
    // The answer joins it through inReplyTo.
    let answer = send(
        &pool,
        "claude",
        json!({"to": "copilot", "type": "question.answer",
        "inReplyTo": asked["messageId"], "payload": {"answer": "7081"}}),
    )
    .await;
    assert_eq!(answer["threadId"], asked["threadId"]);
}

#[tokio::test]
async fn a_zip_export_without_receipts_keeps_the_receipts_folder() {
    let _env = UsageDbEnv::new().await;
    let pool = open_pool().await.unwrap();
    send(&pool, "copilot", request("claude", "Unread")).await;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("out.zip");
    ops::run(
        &pool,
        "export",
        &json!({"target": target.display().to_string()}),
        &who("claude"),
        None,
    )
    .await
    .unwrap();
    let unpacked = dir.path().join("unpacked");
    zip::ZipArchive::new(std::fs::File::open(&target).unwrap())
        .unwrap()
        .extract(&unpacked)
        .unwrap();
    assert!(
        unpacked.join("mailbox/receipts").is_dir(),
        "no receipts folder in the zip"
    );
    assert_eq!(check_export(&unpacked), 1);
    run_v1_validator(&unpacked);
}

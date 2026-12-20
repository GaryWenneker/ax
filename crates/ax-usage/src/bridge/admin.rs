//! The bridge as AX Admin shows it, and the user's decisions written from
//! there (spec ax-bridge-v2, section 1, "Authority and safety").
//!
//! [`decide`] is the only code that writes with [`Writer::Admin`]. The remote
//! MCP server calls it for `ax_bridge_admin`, a tool it offers only to a
//! signed-in credential with the project's admin grant; the local MCP server,
//! the CLI, imports, offline events and push/pull have no path to it.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use sqlx::SqlitePool;

use super::ops;
use super::store::{self, Origin, Stored, Writer};
use super::validate::MOVE_STATES;

/// The actions of `ax_bridge_admin`.
pub const ACTIONS: &[&str] = &["overview", "thread", "approve", "deny", "move"];
/// The actions that write.
pub const WRITE_ACTIONS: &[&str] = &["approve", "deny", "move"];

fn arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn message_row(m: &Stored, read_by: Vec<String>) -> Value {
    json!({
        "seq": m.seq,
        "messageId": m.id(),
        "threadId": m.thread(),
        "type": m.kind(),
        "priority": m.priority(),
        "from": m.from(),
        "to": m.to(),
        "createdAt": m.text("created_at"),
        "title": ops::title_of(m),
        "origin": m.origin,
        "requiresApproval": m.envelope.get("requires_approval").and_then(Value::as_bool) == Some(true),
        "countsAsUser": store::counts_as_user(m),
        "session": m.envelope.pointer("/from/ax_session"),
        "readBy": read_by,
    })
}

/// Every approval and task move, newest last, with who wrote it, when, where
/// it came from and whether it is the user's word on this machine.
fn decisions(messages: &[Stored]) -> Vec<Value> {
    messages
        .iter()
        .filter(|m| super::validate::USER_ONLY_TYPES.contains(&m.kind()))
        .map(|m| {
            json!({
                "seq": m.seq,
                "messageId": m.id(),
                "type": m.kind(),
                "target": m.payload("message_id"),
                "taskId": m.payload("task_id"),
                "state": m.payload("state"),
                "reason": m.payload("reason"),
                "decidedBy": m.payload("decided_by"),
                "decidedAt": m.text("created_at"),
                "origin": m.origin,
                "countsAsUser": store::counts_as_user(m),
            })
        })
        .collect()
}

/// Threads, tasks, findings, the newest messages and every decision.
pub async fn overview(pool: &SqlitePool, args: &Value) -> Result<Value, String> {
    let limit = args
        .get("limit")
        .and_then(Value::as_i64)
        .map_or(200, |n| n.clamp(1, 2000));
    let messages = store::list(pool, &store::Query::default()).await?;
    let receipts = store::receipts(pool, None).await?;
    let mut read_by: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for r in &receipts {
        read_by
            .entry(r.message_id.as_str())
            .or_default()
            .push(r.agent.clone());
    }
    let sessions = store::thread_sessions(pool, None).await?;
    let mut threads: BTreeMap<String, Value> = BTreeMap::new();
    for m in &messages {
        let t = threads.entry(m.thread().to_string()).or_insert_with(|| {
            json!({
                "threadId": m.thread(),
                "messages": 0,
                "participants": [],
                "firstSeq": m.seq,
                "title": ops::title_of(m),
                "sessions": [],
            })
        });
        t["messages"] = json!(t["messages"].as_i64().unwrap_or(0) + 1);
        t["lastSeq"] = json!(m.seq);
        t["updatedAt"] = json!(m.text("created_at"));
        t["lastType"] = json!(m.kind());
        for who in [m.from(), m.to()] {
            let list = t["participants"].as_array_mut().expect("array");
            if who != "any" && !list.iter().any(|p| p == who) {
                list.push(json!(who));
            }
        }
    }
    for s in &sessions {
        if let Some(t) = threads.get_mut(&s.thread_id) {
            t["sessions"].as_array_mut().expect("array").push(json!(s));
        }
    }
    let mut threads: Vec<Value> = threads.into_values().collect();
    threads.sort_by_key(|t| std::cmp::Reverse(t["lastSeq"].as_i64().unwrap_or(0)));
    let links = store::task_links(pool).await?;
    let mut tasks = ops::task_states(pool).await?;
    for t in &mut tasks {
        let id = t["taskId"].as_str().unwrap_or("").to_string();
        t["durable"] = json!(links.iter().filter(|l| l.task_id == id).collect::<Vec<_>>());
    }
    let newest: Vec<Value> = messages
        .iter()
        .rev()
        .take(limit as usize)
        .map(|m| message_row(m, read_by.get(m.id()).cloned().unwrap_or_default()))
        .collect();
    let pending: Vec<Value> = tasks
        .iter()
        .filter(|t| t["approval"] == "needed")
        .cloned()
        .collect();
    Ok(json!({
        "threads": threads,
        "tasks": tasks,
        "findings": ops::finding_states(pool).await?,
        "messages": newest,
        "decisions": decisions(&messages),
        "pending": pending,
        "total": messages.len(),
        "text": format!(
            "{} thread(s), {} task(s), {} waiting for approval, {} message(s).",
            threads.len(),
            tasks.len(),
            pending.len(),
            messages.len()
        ),
    }))
}

/// Every message of one thread with its full envelope and receipts.
pub async fn thread(pool: &SqlitePool, args: &Value) -> Result<Value, String> {
    let id = arg(args, "thread").ok_or("thread needs a thread id")?;
    let messages = store::list(
        pool,
        &store::Query {
            thread: Some(id.to_string()),
            ..Default::default()
        },
    )
    .await?;
    if messages.is_empty() {
        return Err(format!("no thread {id}"));
    }
    let mut rows = Vec::new();
    for m in &messages {
        let receipts = store::receipts(pool, Some(m.id())).await?;
        let mut row = message_row(m, receipts.iter().map(|r| r.agent.clone()).collect());
        row["envelope"] = m.envelope.clone();
        row["receipts"] = json!(receipts);
        rows.push(row);
    }
    Ok(json!({
        "threadId": id,
        "messages": rows,
        "sessions": store::thread_sessions(pool, Some(id)).await?,
        "decisions": decisions(&messages),
        "text": format!("Thread {id}: {} message(s)", messages.len()),
    }))
}

/// The `task.request` a decision is about: by its message id, `#seq` or task id.
async fn request_for(pool: &SqlitePool, key: &str) -> Result<Stored, String> {
    let all = store::list(pool, &store::Query::default()).await?;
    let seq = key.trim_start_matches('#').parse::<i64>().ok();
    all.into_iter()
        .rev()
        .find(|m| {
            m.kind() == "task.request"
                && (m.id() == key || Some(m.seq) == seq || m.payload("task_id") == Some(key))
        })
        .ok_or_else(|| format!("no task.request {key}"))
}

fn needs_approval(m: &Stored) -> bool {
    m.envelope.get("requires_approval").and_then(Value::as_bool) == Some(true)
        || m.payload("autonomy") == Some("act_with_approval")
}

/// Writes the user's approval, denial or task move. `approver` is who signed
/// in to AX Admin (the remote server's principal); it is stored in the
/// payload as `decided_by`.
pub async fn decide(
    pool: &SqlitePool,
    action: &str,
    args: &Value,
    approver: &str,
) -> Result<Value, String> {
    let approver = approver.trim();
    if approver.is_empty() {
        return Err("a decision needs the signed-in user".into());
    }
    let (kind, to, thread, reply_to, payload) = match action {
        "approve" | "deny" => {
            let key = arg(args, "message")
                .or_else(|| arg(args, "task"))
                .ok_or("approve and deny need message (a task.request id, #seq or task id)")?;
            let request = request_for(pool, key).await?;
            if !needs_approval(&request) {
                return Err(format!(
                    "{} does not ask for approval",
                    request.payload("task_id").unwrap_or(request.id())
                ));
            }
            let all = store::list(
                pool,
                &store::Query {
                    thread: Some(request.thread().to_string()),
                    ..Default::default()
                },
            )
            .await?;
            if let Some(done) = all.iter().find(|m| {
                m.kind().starts_with("approval.")
                    && store::counts_as_user(m)
                    && m.payload("message_id") == Some(request.id())
            }) {
                return Err(format!(
                    "{} is already {} (#{}); a decision is never changed",
                    request.payload("task_id").unwrap_or(request.id()),
                    if done.kind() == "approval.grant" {
                        "approved"
                    } else {
                        "denied"
                    },
                    done.seq
                ));
            }
            let mut payload = json!({
                "message_id": request.id(),
                "task_id": request.payload("task_id"),
                "decided_by": approver,
            });
            let kind = if action == "approve" {
                if let Some(note) = arg(args, "note") {
                    payload["note"] = json!(note);
                }
                "approval.grant"
            } else {
                payload["reason"] = json!(arg(args, "reason").ok_or("deny needs a reason")?);
                "approval.deny"
            };
            (
                kind,
                request.to().to_string(),
                request.thread().to_string(),
                Some(request.id().to_string()),
                payload,
            )
        }
        "move" => {
            let task = arg(args, "task").ok_or("move needs task (T-NNN)")?;
            let state = arg(args, "state").ok_or("move needs state")?;
            if !MOVE_STATES.contains(&state) {
                return Err(format!("state must be one of {}", MOVE_STATES.join(", ")));
            }
            let request = request_for(pool, task).await?;
            let mut payload = json!({ "task_id": task, "state": state, "decided_by": approver });
            if let Some(reason) = arg(args, "reason") {
                payload["reason"] = json!(reason);
            }
            (
                "task.move",
                request.to().to_string(),
                request.thread().to_string(),
                Some(request.id().to_string()),
                payload,
            )
        }
        other => {
            return Err(format!(
                "unknown action {other}; one of {}",
                ACTIONS.join(", ")
            ))
        }
    };
    let message_id = super::new_message_id("user");
    let mut envelope = json!({
        "protocol": "ax.bridge",
        "schema_version": 1,
        "message_id": message_id,
        "thread_id": thread,
        "created_at": store::now_rfc3339(),
        "from": { "agent": "user", "host": "ax-admin" },
        "to": { "agent": to },
        "type": kind,
        "priority": "P1",
        "payload": payload,
    });
    if let Some(parent) = reply_to {
        envelope["in_reply_to"] = json!(parent);
    }
    let stored = store::insert_message(pool, envelope, Origin::Local, Writer::Admin).await?;
    Ok(json!({
        "messageId": stored.id(),
        "seq": stored.seq,
        "type": stored.kind(),
        "threadId": stored.thread(),
        "decidedBy": approver,
        "decidedAt": stored.text("created_at"),
        "countsAsUser": store::counts_as_user(&stored),
        "text": format!(
            "{} written as #{} by {approver} in thread {}.",
            stored.kind(),
            stored.seq,
            stored.thread()
        ),
    }))
}

/// Runs one `ax_bridge_admin` action for the signed-in `approver`.
pub async fn run(
    pool: &SqlitePool,
    action: &str,
    args: &Value,
    approver: &str,
) -> Result<Value, String> {
    match action {
        "overview" => overview(pool, args).await,
        "thread" => thread(pool, args).await,
        _ => decide(pool, action, args, approver).await,
    }
}

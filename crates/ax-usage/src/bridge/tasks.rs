//! Bridge tasks as ax durable tasks (spec ax-bridge-v2, section 2.4).
//!
//! When an agent sends `task.accept` for `T-NNN` from a known ax session, a
//! durable task named `T-NNN` starts in that session. `task.progress` from the
//! same agent is a checkpoint; `task.result` and `task.fail` finish it with
//! the evidence. Only messages sent on this machine through `ax bridge` or
//! `ax_bridge` with a session follow a durable task; imported, pulled and
//! offline messages never do.

use std::path::Path;

use serde_json::{json, Value};
use sqlx::SqlitePool;

use super::store::{self, Stored, TaskLink};

/// The id in `<ax_durable_task id=tsk_... status=...>`.
fn durable_id(text: &str) -> Option<String> {
    let rest = text.split("id=").nth(1)?;
    let id: String = rest
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '>')
        .collect();
    (!id.is_empty()).then_some(id)
}

fn outcome(action: &str, link: &TaskLink) -> Value {
    json!({
        "action": action,
        "taskId": link.task_id,
        "durableTask": link.durable_task,
        "session": link.session_id,
        "state": link.state,
        "text": format!(
            "Durable task {} ({}) {action} in session {}.",
            link.durable_task, link.task_id, link.session_id
        ),
    })
}

fn failed(task_id: &str, error: String) -> Value {
    json!({
        "taskId": task_id,
        "error": error,
        "text": format!("Durable task for {task_id} not updated: {error}"),
    })
}

/// Follows one message the caller just sent with its durable task. Returns
/// what was done (`null` when the message is not a task step that maps to
/// one). A failure here never undoes the message: it is reported instead.
pub(crate) async fn follow(
    pool: &SqlitePool,
    m: &Stored,
    agent: &str,
    session: &str,
    project_root: Option<&Path>,
) -> Value {
    let Some(task_id) = m.payload("task_id").map(str::to_string) else {
        return Value::Null;
    };
    match m.kind() {
        "task.accept" => {
            let Some(root) = project_root else {
                return failed(&task_id, "no project root".into());
            };
            match start(pool, m, &task_id, agent, session, root).await {
                Ok(v) => v,
                Err(e) => failed(&task_id, e),
            }
        }
        "task.progress" | "task.result" | "task.fail" => {
            let link = match store::task_link(pool, &task_id, agent).await {
                Ok(Some(link)) if link.state == "running" => link,
                Ok(_) => return Value::Null,
                Err(e) => return failed(&task_id, e),
            };
            match step(pool, m, link).await {
                Ok(v) => v,
                Err(e) => failed(&task_id, e),
            }
        }
        _ => Value::Null,
    }
}

async fn start(
    pool: &SqlitePool,
    m: &Stored,
    task_id: &str,
    agent: &str,
    session: &str,
    root: &Path,
) -> Result<Value, String> {
    if let Some(link) = store::task_link(pool, task_id, agent).await? {
        if link.state == "running" {
            return Ok(outcome("already running", &link));
        }
    }
    let request = store::list(
        pool,
        &store::Query {
            thread: Some(m.thread().to_string()),
            ..Default::default()
        },
    )
    .await?
    .into_iter()
    .find(|r| r.kind() == "task.request" && r.payload("task_id") == Some(task_id));
    let input = json!({
        "bridge": {
            "taskId": task_id,
            "threadId": m.thread(),
            "acceptedBy": agent,
            "acceptMessage": m.id(),
            "requestMessage": request.as_ref().map(|r| r.id()),
            "requester": request.as_ref().map(|r| r.from()),
            "title": request.as_ref().and_then(|r| r.payload("title")),
            "plan": m.payload("plan"),
        }
    });
    let text = crate::durable::durable_project_apply(
        root,
        session,
        &json!({ "action": "task_start", "kind": task_id, "input": input }),
    )
    .await?;
    let durable_task = durable_id(&text).ok_or_else(|| format!("unexpected answer: {text}"))?;
    let link = TaskLink {
        task_id: task_id.to_string(),
        agent: agent.to_string(),
        session_id: session.to_string(),
        project_root: root.display().to_string(),
        durable_task,
        state: "running".into(),
    };
    store::save_task_link(pool, &link).await?;
    Ok(outcome("started", &link))
}

async fn step(pool: &SqlitePool, m: &Stored, mut link: TaskLink) -> Result<Value, String> {
    let root = Path::new(&link.project_root).to_path_buf();
    let payload = &m.envelope["payload"];
    let (request, action) = match m.kind() {
        "task.progress" => (
            json!({
                "action": "task_checkpoint",
                "task": link.durable_task,
                "phase": "progress",
                "checkpoint": {
                    "summary": payload.get("summary"),
                    "percent": payload.get("percent"),
                    "messageId": m.id(),
                    "seq": m.seq,
                },
            }),
            "checkpointed",
        ),
        kind => {
            let result = if kind == "task.result" {
                json!({
                    "status": payload.get("status"),
                    "summary": payload.get("summary"),
                    "evidence": payload.get("evidence"),
                    "messageId": m.id(),
                })
            } else {
                json!({
                    "status": "failed",
                    "reason": payload.get("reason"),
                    "evidence": payload.get("evidence"),
                    "messageId": m.id(),
                })
            };
            link.state = "finished".into();
            (
                json!({ "action": "task_finish", "task": link.durable_task, "result": result }),
                "finished",
            )
        }
    };
    crate::durable::durable_project_apply(&root, &link.session_id, &request).await?;
    store::save_task_link(pool, &link).await?;
    Ok(outcome(action, &link))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_durable_id_is_read_from_the_answer() {
        assert_eq!(
            super::durable_id("<ax_durable_task id=tsk_ab12 status=running phase=start>")
                .as_deref(),
            Some("tsk_ab12")
        );
        assert_eq!(super::durable_id("nothing"), None);
    }
}

//! `ax_answer`: a short written answer from ax's local answer model, for `ax answer`,
//! agents and AX Admin. An MCP call returns once, so an answer is a job: `start` returns
//! its id at once and `poll` reads the text so far. Without an answer model the reply is
//! `{available:false}` and the caller keeps its own (extractive) answer.
//!
//! The model never replaces the agent in the IDE; it only words what ax found.

use ax_neural::semantic::answer_model::{self, preflight, JobKind};
use serde_json::{json, Value};

fn job_arg(args: &Value) -> Result<String, String> {
    args.get("job")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string())
        .ok_or_else(|| "job required: the id `start` returned".to_string())
}

fn with_text(mut value: Value, text: String) -> Value {
    if let Some(map) = value.as_object_mut() {
        map.insert("text".into(), json!(text));
    }
    value
}

fn status() -> Value {
    let s = answer_model::status_json();
    let backend = ax_neural::semantic::cli_backend::chosen();
    json!({
        "available": answer_model::can_answer(),
        "backend": backend.map_or("local", |v| v.id()),
        "by": backend.map_or(answer_model::BY_LOCAL, |v| v.label()),
        "model": s["model"],
        "modelName": s["modelName"],
        "loaded": s["loaded"],
        "built": s["built"],
        "agentNote": s["agentNote"],
    })
}

/// What `start` needs when the caller brings no context: ax finds it first.
pub struct Found {
    pub history: Option<Value>,
    pub memories: Option<Value>,
}

/// Handles every action. `find` gathers history and memories for a question when the
/// caller passed neither (CLI, agents); AX Admin passes what it already found.
pub async fn handle<F, Fut>(args: &Value, find: F) -> Result<Value, String>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Found>,
{
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("status");
    match action {
        "status" => {
            let value = status();
            let text = match value["modelName"].as_str() {
                _ if value["backend"] != "local" => {
                    format!("Answers come from {}.", value["by"].as_str().unwrap_or(""))
                }
                Some(name) if value["available"] == true => format!("Answers come from {name}."),
                _ => "No answer model is on; run `ax model list` to pick one.".to_string(),
            };
            Ok(with_text(value, text))
        }
        "start" => {
            if !answer_model::can_answer() {
                return Ok(with_text(
                    json!({ "available": false }),
                    "No answer model is on.".into(),
                ));
            }
            let question = args
                .get("question")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .ok_or("question required")?
                .to_string();
            let history = args.get("history").filter(|v| v.is_object()).cloned();
            let memories = args.get("memories").filter(|v| v.is_object()).cloned();
            let found = if history.is_none() && memories.is_none() {
                find(question.clone()).await
            } else {
                Found { history, memories }
            };
            // A follow-up in a chat: its earlier turns, oldest first.
            let conversation = earlier_turns(args);
            let job = answer_model::start_answer(
                &question,
                found.history.as_ref(),
                found.memories.as_ref(),
                conversation,
            )?;
            Ok(with_text(
                json!({ "available": true, "job": job }),
                format!("Writing an answer; poll with {{\"action\":\"poll\",\"job\":\"{job}\"}}."),
            ))
        }
        "poll" => {
            let id = job_arg(args)?;
            let view = answer_model::job(&id).ok_or_else(|| format!("no job '{id}'"))?;
            let mut value = view.answer_json();
            let text = value["text"].as_str().unwrap_or("").to_string();
            // `text` is the answer; `inject` is what an agent reads.
            value["inject"] = json!(match (&value["reaction"], view.done) {
                (Value::String(r), _) => format!("{r}\n{text}"),
                _ => text,
            });
            if view.data["terms"] == true {
                value["terms"] = json!(crate::code_meaning::terms_of(&view.raw));
            }
            Ok(value)
        }
        // Code search: a question as search terms, or an answer over the symbols found.
        "terms" | "code" => crate::code_meaning::answer_action(action, args),
        "backends" | "backend" | "test" => crate::answer_backends::handle(action, args).await,
        "cancel" => {
            let id = job_arg(args)?;
            let stopped = if id.starts_with("pf_") {
                preflight::choose(&id, "skip").is_ok_and(|r| r.choice.as_deref() == Some("skip"))
            } else {
                answer_model::cancel(&id)
            };
            Ok(with_text(
                json!({ "job": id, "cancelled": stopped }),
                if stopped { "Stopped." } else { "Not running." }.into(),
            ))
        }
        "choose" if job_arg(args)?.starts_with("pf_") => {
            // A preflight model step: kept as a file, so AX Admin can answer for the
            // agent of another process.
            let id = job_arg(args)?;
            let choice = args.get("choice").and_then(Value::as_str).unwrap_or("");
            let record = preflight::choose(&id, choice)?;
            Ok(with_text(
                json!({ "job": id, "choice": choice, "ok": true, "state": record.state }),
                match choice {
                    "skip" => "The agent gets the standard preflight.".to_string(),
                    _ => "ax keeps searching; the agent waits.".to_string(),
                },
            ))
        }
        "choose" => {
            let id = job_arg(args)?;
            let choice = args.get("choice").and_then(Value::as_str).unwrap_or("");
            let ok = match choice {
                "wait" => answer_model::mark_waiting(&id),
                "skip" => answer_model::cancel(&id),
                other => return Err(format!("choice must be wait or skip, not '{other}'")),
            };
            Ok(with_text(
                json!({ "job": id, "choice": choice, "ok": ok }),
                format!(
                    "{choice}: {}",
                    if ok { "done" } else { "the job is not running" }
                ),
            ))
        }
        "jobs" => {
            let now = ax_neural::semantic::now_ms();
            let mut jobs: Vec<Value> = preflight::list()
                .into_iter()
                .map(|r| {
                    json!({
                        "job": r.job,
                        "kind": "preflight",
                        "prompt": r.prompt,
                        "elapsedMs": r.finished_ms.unwrap_or(now) - r.started_ms,
                        "state": r.state,
                        "waiting": r.choice.as_deref() == Some("wait"),
                    })
                })
                .collect();
            jobs.extend(answer_model::jobs().into_iter().map(|j| {
                json!({
                    "job": j.job,
                    "kind": j.kind,
                    "prompt": j.prompt,
                    "elapsedMs": j.elapsed_ms,
                    "state": j.state,
                    "waiting": j.waiting,
                })
            }));
            let running = jobs.iter().filter(|j| j["state"] == "running").count();
            Ok(with_text(
                json!({ "jobs": jobs }),
                format!("{running} model job(s) running."),
            ))
        }
        "warm" => {
            answer_model::warm();
            Ok(with_text(status(), "Loading the answer model.".into()))
        }
        other => Err(format!(
            "unknown action '{other}'; use status, start, poll, cancel, choose, jobs, warm, terms, code, backends, backend or test"
        )),
    }
}

/// `choose` and `cancel` change a running job; nothing here writes the project.
pub fn kind_of(job: &str) -> Option<JobKind> {
    answer_model::job(job).map(|j| j.kind)
}

/// The tool schema; `tool_schemas.rs` adds it to the full list.
pub fn schema() -> Value {
    json!({
        "name": "ax_answer",
        "description": "A short Markdown answer from ax's local answer model over what ax found (history, memories); CLI: ax answer. It never replaces you, the agent. action=start {question, history?, memories?, earlierTurns?} returns {job} at once ({available:false} without a model); poll {job} returns {text, reaction, done}; cancel {job}; jobs lists running model jobs; choose {job, choice: wait|skip} answers a preflight model job; status. Code search: terms {question} writes search terms for code names (Dutch and English; poll returns `terms`), code {question, symbols:[{kind,name,file,signature?,doc?}]} a short answer citing them as [1], [2]. Answer backend of this machine: backends lists the vendor CLIs (Claude, Copilot, Codex, Cursor: installed, version, signed in, install help), backend {backend} chooses one or local, test {backend} runs a tiny probe. A CLI uses its own login, never an API key, with every tool off.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["status", "start", "poll", "cancel", "choose", "jobs", "warm", "terms", "code", "backends", "backend", "test"],
                    "default": "status"
                },
                "question": { "type": "string" },
                "history": { "type": "object", "description": "An ax_history format=json answer; found by ax when left out." },
                "memories": { "type": "object", "description": "An ax_recall answer; found by ax when left out." },
                "earlierTurns": { "type": "array", "items": { "type": "object" }, "description": "start and code: the earlier turns of a chat this question follows up on, oldest first: [{role: user|assistant, text}]; the last 6 are used." },
                "job": { "type": "string" },
                "symbols": { "type": "array", "items": { "type": "object" }, "description": "code: the symbols found, numbered in this order." },
                "choice": { "type": "string", "enum": ["wait", "skip"] },
                "backend": { "type": "string", "enum": ["local", "claude", "copilot", "codex", "cursor"], "description": "backend: the answer backend of this machine to choose; test: the vendor CLI to probe." }
            }
        }
    })
}

/// The earlier turns of the chat a follow-up belongs to (`earlierTurns`, `[{role, text}]`).
/// Not named `conversation`: over remote MCP that key is a chat id and is checked as one.
pub(crate) fn earlier_turns(args: &Value) -> Option<&Value> {
    args.get("earlierTurns")
        .or_else(|| args.get("conversation"))
        .filter(|v| v.is_array())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn nothing(_: String) -> Found {
        Found {
            history: None,
            memories: None,
        }
    }

    #[tokio::test]
    async fn status_jobs_and_errors_are_clear() {
        let s = handle(&json!({ "action": "status" }), nothing)
            .await
            .unwrap();
        assert!(s.get("available").is_some());
        assert!(s["agentNote"].as_str().unwrap().contains("never replaces"));
        let err = handle(&json!({ "action": "zap" }), nothing)
            .await
            .unwrap_err();
        assert!(err.contains("unknown action"));
        let err = handle(&json!({ "action": "poll" }), nothing)
            .await
            .unwrap_err();
        assert!(err.contains("job required"));
        let err = handle(&json!({ "action": "poll", "job": "nope" }), nothing)
            .await
            .unwrap_err();
        assert!(err.contains("no job"));
        let jobs = handle(&json!({ "action": "jobs" }), nothing).await.unwrap();
        assert!(jobs["jobs"].is_array());
        let err = handle(
            &json!({ "action": "choose", "job": "x", "choice": "later" }),
            nothing,
        )
        .await
        .unwrap_err();
        assert!(err.contains("wait or skip"));
    }

    #[tokio::test]
    async fn poll_splits_the_reaction_and_choose_skip_cancels() {
        let (id, sink) =
            answer_model::register_job(JobKind::Preflight, "why", Some("axs_t"), Value::Null);
        sink.push("🤔\nNot sure.");
        let p = handle(&json!({ "action": "poll", "job": id }), nothing)
            .await
            .unwrap();
        assert_eq!(p["reaction"], "🤔");
        assert_eq!(p["text"], "Not sure.");
        assert_eq!(p["done"], false);
        assert_eq!(kind_of(&id), Some(JobKind::Preflight));
        let c = handle(
            &json!({ "action": "choose", "job": id, "choice": "skip" }),
            nothing,
        )
        .await
        .unwrap();
        assert_eq!(c["ok"], true);
        assert!(sink.cancelled());
        let p = handle(&json!({ "action": "poll", "job": id }), nothing)
            .await
            .unwrap();
        assert_eq!(p["done"], true);
        assert_eq!(p["state"], "cancelled");
    }
}

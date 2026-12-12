//! The user's choice while ax's answer model is still working on a preflight, asked by the
//! MCP client itself (`elicitation/create`) instead of by the agent.
//!
//! This sits in front of the engine, on the stdio connection (the embedded server and the
//! proxy to the daemon). When the client declared `capabilities.elicitation` and an
//! `ax_preflight` reply is pending (`modelPending`), the reply is held back: the client is
//! asked "Wait / Go on without it", and ax keeps calling `ax_preflight` with the job and
//! `choice: wait` itself. When the model finishes first, the question is withdrawn
//! (`notifications/cancelled`) and the full preflight answers the original call. "Go on
//! without it" (or declining, or closing the question) calls it with `choice: skip`, which
//! answers with the standard preflight. Without the capability the agent gets the pending
//! text, as before. The remote HTTP server answers with JSON only (no server-to-client
//! requests), so remote clients always get the pending text.

use serde_json::{json, Value};
use std::collections::HashMap;

/// Ids ax gives its own messages on the connection.
const ELICIT_PREFIX: &str = "ax-elicit-";
const CALL_PREFIX: &str = "ax-model-call-";
/// How long one internal wait call may take: short, so a daemon serving other clients is
/// never held long and a "Go on without it" is acted on quickly.
pub const POLL_WAIT_MS: u64 = 1_000;

/// Whether the client's `initialize` declared it can answer `elicitation/create`.
pub fn client_supports(initialize_params: &Value) -> bool {
    initialize_params
        .pointer("/capabilities/elicitation")
        .is_some_and(|v| !v.is_null())
}

/// The job of a pending `ax_preflight` reply (a JSON-RPC response), if it is one.
pub fn pending_job(response: &Value) -> Option<String> {
    let result = response.get("result")?;
    if let Some(job) = result
        .pointer("/structuredContent/modelPending/job")
        .and_then(Value::as_str)
    {
        return Some(job.to_string());
    }
    // A text-only client gets no structured content: read the job from the text.
    let text = result.pointer("/content/0/text").and_then(Value::as_str)?;
    let start = text.find("<ax_model_pending job=\"")? + "<ax_model_pending job=\"".len();
    let end = text[start..].find('"')? + start;
    Some(text[start..end].to_string())
}

/// The `elicitation/create` request for a pending preflight.
pub fn request(id: &str, prompt: &str) -> Value {
    let mut short: String = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if short.chars().count() > 80 {
        short = short.chars().take(79).collect::<String>() + "…";
    }
    let message = if short.is_empty() {
        "ax's model needs longer to search for this prompt. Wait for it, or go on without it?"
            .to_string()
    } else {
        format!("ax's model needs longer for \"{short}\". Wait for it, or go on without it?")
    };
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "elicitation/create",
        "params": {
            "message": message,
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "choice": {
                        "type": "string",
                        "title": "ax is still searching",
                        "enum": ["wait", "skip"],
                        "enumNames": ["Wait", "Go on without it"],
                        "default": "wait"
                    }
                },
                "required": ["choice"]
            }
        }
    })
}

/// Withdraws a question the model made unnecessary.
pub fn cancelled(id: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": id, "reason": "ax's model finished" }
    })
}

/// The user's answer: only an accepted "wait" waits.
pub fn wants_wait(response: &Value) -> bool {
    let result = response.get("result");
    result.and_then(|r| r.get("action")).and_then(Value::as_str) == Some("accept")
        && result
            .and_then(|r| r.pointer("/content/choice"))
            .and_then(Value::as_str)
            == Some("wait")
}

/// A message ax sends or receives on the connection.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// To the MCP client.
    Client(Value),
    /// To the engine (the daemon, or this process): a `tools/call`.
    Engine(Value),
}

#[derive(Debug)]
struct Active {
    /// The id of the client's `ax_preflight` call.
    original: Value,
    job: String,
    session: Option<Value>,
    /// The question, while it is open.
    question: Option<String>,
    /// Set once "go on without it" was sent: later wait replies are dropped.
    skipped: bool,
}

/// What the stdio front knows about the connection.
#[derive(Debug, Default)]
pub struct Front {
    supported: bool,
    /// Open `ax_preflight` calls of the client: id → its arguments.
    calls: HashMap<String, Value>,
    /// Pending preflights handled here, by number.
    active: HashMap<u64, Active>,
    next: u64,
}

fn key(id: &Value) -> String {
    id.to_string()
}

fn number_of(id: &str, prefix: &str) -> Option<u64> {
    id.strip_prefix(prefix)?.split('-').next()?.parse().ok()
}

impl Front {
    pub fn supported(&self) -> bool {
        self.supported
    }

    /// Forgets the internal calls (the engine they went to is gone).
    pub fn reset(&mut self) {
        self.active.clear();
        self.calls.clear();
    }

    fn call(&mut self, n: u64, kind: &str, choice: &str) -> Out {
        let active = &self.active[&n];
        let mut args =
            json!({ "modelJob": active.job, "choice": choice, "modelWaitMs": POLL_WAIT_MS });
        if let Some(session) = &active.session {
            args["session"] = session.clone();
        }
        self.next += 1;
        Out::Engine(json!({
            "jsonrpc": "2.0",
            "id": format!("{CALL_PREFIX}{n}-{kind}-{}", self.next),
            "method": "tools/call",
            "params": { "name": "ax_preflight", "arguments": args },
        }))
    }

    /// A message from the client. `Some` when it was for ax's front only (the answer to a
    /// question); `None` when it goes on to the engine as it is.
    pub fn on_client(&mut self, msg: &Value) -> Option<Vec<Out>> {
        match msg.get("method").and_then(Value::as_str) {
            Some("initialize") => {
                self.supported = msg.get("params").is_some_and(client_supports);
                return None;
            }
            Some("tools/call") => {
                if msg.pointer("/params/name").and_then(Value::as_str) == Some("ax_preflight") {
                    if let Some(id) = msg.get("id").filter(|id| !id.is_null()) {
                        let args = msg
                            .pointer("/params/arguments")
                            .cloned()
                            .unwrap_or(Value::Null);
                        self.calls.insert(key(id), args);
                    }
                }
                return None;
            }
            Some(_) => return None,
            None => {}
        }
        let id = msg.get("id").and_then(Value::as_str)?;
        let n = number_of(id, ELICIT_PREFIX)?;
        let Some(active) = self.active.get_mut(&n) else {
            return Some(Vec::new());
        };
        active.question = None;
        if wants_wait(msg) || active.skipped {
            return Some(Vec::new());
        }
        active.skipped = true;
        Some(vec![self.call(n, "skip", "skip")])
    }

    /// A message from the engine. `Some` when the front handles it (a pending preflight
    /// it now asks about, or the answer to its own call); `None` to pass it on.
    pub fn on_engine(&mut self, msg: &Value) -> Option<Vec<Out>> {
        if msg.get("method").is_some() {
            return None;
        }
        let id = msg.get("id")?;
        if let Some(n) = id.as_str().and_then(|s| number_of(s, CALL_PREFIX)) {
            return Some(self.on_own_reply(n, id.as_str().unwrap_or(""), msg));
        }
        let args = self.calls.remove(&key(id))?;
        if !self.supported {
            return None;
        }
        let job = pending_job(msg)?;
        self.next += 1;
        let n = self.next;
        let question = format!("{ELICIT_PREFIX}{n}");
        let prompt = args.get("prompt").and_then(Value::as_str).unwrap_or("");
        let ask = request(&question, prompt);
        self.active.insert(
            n,
            Active {
                original: id.clone(),
                job,
                session: args.get("session").cloned(),
                question: Some(question),
                skipped: false,
            },
        );
        let wait = self.call(n, "wait", "wait");
        Some(vec![Out::Client(ask), wait])
    }

    fn on_own_reply(&mut self, n: u64, id: &str, msg: &Value) -> Vec<Out> {
        let Some(active) = self.active.get(&n) else {
            return Vec::new();
        };
        let is_skip = id.contains("-skip-");
        // After "go on without it", only the skip call answers the client.
        if active.skipped && !is_skip {
            return Vec::new();
        }
        if !is_skip && msg.get("error").is_none() && pending_job(msg).is_some() {
            return vec![self.call(n, "wait", "wait")];
        }
        let active = self.active.remove(&n).expect("checked above");
        let mut out = Vec::new();
        if let Some(question) = &active.question {
            out.push(Out::Client(cancelled(question)));
        }
        let mut reply = msg.clone();
        reply["id"] = active.original;
        out.push(Out::Client(reply));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init(elicitation: bool) -> Value {
        let caps = if elicitation {
            json!({ "elicitation": {} })
        } else {
            json!({})
        };
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":caps}})
    }

    fn preflight_call(id: u64) -> Value {
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"ax_preflight","arguments":{"prompt":"Hoe werkt de login?","session":"axs_1"}}})
    }

    fn pending(id: Value, job: &str) -> Value {
        json!({"jsonrpc":"2.0","id":id,"result":{
            "content":[{"type":"text","text":format!("<ax_model_pending job=\"{job}\" elapsed_ms=\"251\">…</ax_model_pending>")}],
            "structuredContent":{"modelPending":{"job":job}}}})
    }

    fn full(id: Value) -> Value {
        json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":"<ax_policy>rules</ax_policy>"}]}})
    }

    fn engine_call(out: &Out) -> (String, Value) {
        match out {
            Out::Engine(v) => (
                v["id"].as_str().unwrap().to_string(),
                v["params"]["arguments"].clone(),
            ),
            other => panic!("expected an engine call, got {other:?}"),
        }
    }

    fn client(out: &Out) -> &Value {
        match out {
            Out::Client(v) => v,
            other => panic!("expected a client message, got {other:?}"),
        }
    }

    fn start(front: &mut Front) -> (String, String) {
        assert!(front.on_client(&init(true)).is_none());
        assert!(front.on_client(&preflight_call(7)).is_none());
        let out = front.on_engine(&pending(json!(7), "pf_a")).unwrap();
        assert_eq!(out.len(), 2);
        let ask = client(&out[0]);
        assert_eq!(ask["method"], "elicitation/create");
        assert!(ask["params"]["message"]
            .as_str()
            .unwrap()
            .contains("Hoe werkt de login?"));
        let (call, args) = engine_call(&out[1]);
        assert_eq!(args["modelJob"], "pf_a");
        assert_eq!(args["choice"], "wait");
        assert_eq!(args["session"], "axs_1");
        (ask["id"].as_str().unwrap().to_string(), call)
    }

    #[test]
    fn without_the_capability_the_pending_text_goes_to_the_agent() {
        let mut front = Front::default();
        front.on_client(&init(false));
        front.on_client(&preflight_call(1));
        assert!(front.on_engine(&pending(json!(1), "pf_a")).is_none());
    }

    #[test]
    fn a_full_preflight_passes_through() {
        let mut front = Front::default();
        front.on_client(&init(true));
        front.on_client(&preflight_call(1));
        assert!(front.on_engine(&full(json!(1))).is_none());
        assert!(front.on_engine(&full(json!(99))).is_none());
    }

    #[test]
    fn the_model_finishing_first_withdraws_the_question() {
        let mut front = Front::default();
        let (question, call) = start(&mut front);
        // Still running: ax asks again.
        let out = front.on_engine(&pending(json!(call), "pf_a")).unwrap();
        let (call, _) = engine_call(&out[0]);
        // Done: the question is withdrawn and the original call answered.
        let out = front.on_engine(&full(json!(call))).unwrap();
        assert_eq!(client(&out[0])["method"], "notifications/cancelled");
        assert_eq!(client(&out[0])["params"]["requestId"], question.as_str());
        assert_eq!(client(&out[1])["id"], 7);
        assert!(client(&out[1])["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("ax_policy"));
        // A late answer to the withdrawn question is swallowed.
        let late = json!({"jsonrpc":"2.0","id":question,"result":{"action":"cancel"}});
        assert_eq!(front.on_client(&late), Some(Vec::new()));
    }

    #[test]
    fn wait_keeps_waiting_without_a_question() {
        let mut front = Front::default();
        let (question, call) = start(&mut front);
        let answer = json!({"jsonrpc":"2.0","id":question,"result":{"action":"accept","content":{"choice":"wait"}}});
        assert_eq!(front.on_client(&answer), Some(Vec::new()));
        let out = front.on_engine(&full(json!(call))).unwrap();
        assert_eq!(out.len(), 1, "no question left to withdraw");
        assert_eq!(client(&out[0])["id"], 7);
    }

    #[test]
    fn go_on_without_it_skips_and_drops_the_wait_reply() {
        for answer in [
            json!({"action":"accept","content":{"choice":"skip"}}),
            json!({"action":"decline"}),
            json!({"action":"cancel"}),
        ] {
            let mut front = Front::default();
            let (question, wait_call) = start(&mut front);
            let msg = json!({"jsonrpc":"2.0","id":question,"result":answer});
            let out = front.on_client(&msg).unwrap();
            let (skip_call, args) = engine_call(&out[0]);
            assert_eq!(args["choice"], "skip");
            // The wait call still in flight answers nobody.
            assert_eq!(
                front.on_engine(&pending(json!(wait_call), "pf_a")),
                Some(Vec::new())
            );
            let out = front.on_engine(&full(json!(skip_call))).unwrap();
            assert_eq!(out.len(), 1);
            assert_eq!(client(&out[0])["id"], 7);
        }
    }

    #[test]
    fn the_job_is_read_from_the_text_for_a_text_only_client() {
        let mut msg = pending(json!(1), "pf_text");
        msg["result"]
            .as_object_mut()
            .unwrap()
            .remove("structuredContent");
        assert_eq!(pending_job(&msg).as_deref(), Some("pf_text"));
        assert_eq!(pending_job(&full(json!(1))), None);
    }

    #[test]
    fn an_error_on_a_wait_call_answers_the_original_call() {
        let mut front = Front::default();
        let (_, call) = start(&mut front);
        let err = json!({"jsonrpc":"2.0","id":call,"error":{"code":-32000,"message":"gone"}});
        let out = front.on_engine(&err).unwrap();
        assert_eq!(client(&out[1])["id"], 7);
        assert_eq!(client(&out[1])["error"]["message"], "gone");
    }
}

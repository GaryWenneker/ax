//! The ax.bridge message and receipt rules, in Rust.
//!
//! The same checks as the v1 validator (`protocol/validate.cjs` of a v1 bridge
//! folder) for one message: required and unknown fields, types, patterns, the
//! type enum, required payload fields per type, the sender prefix of the
//! message id, the task id form, and the user-only types. v2 adds the type
//! `finding.status`. Checks across messages (an `in_reply_to` that exists, an
//! approval for a known message, attachment checksums) are the store's.

use serde_json::{Map, Value};

/// A named check on one string: the pattern's name for the message, and the check.
type Pattern<'a> = (&'a str, fn(&str) -> bool);

/// The message types of protocol v1, unchanged.
pub const V1_TYPES: &[&str] = &[
    "hello",
    "task.request",
    "task.accept",
    "task.decline",
    "task.progress",
    "task.result",
    "task.fail",
    "task.cancel",
    "finding.report",
    "question.ask",
    "question.answer",
    "context.share",
    "handoff",
    "approval.grant",
    "approval.deny",
    "task.move",
];

/// Types v2 adds. A v1 folder never holds them.
pub const V2_TYPES: &[&str] = &["finding.status"];

/// Types only the user writes: through AX Admin, never through an agent's
/// CLI or MCP call.
pub const USER_ONLY_TYPES: &[&str] = &["approval.grant", "approval.deny", "task.move"];

/// The states of a `finding.status` message.
pub const FINDING_STATES: &[&str] = &["triaged", "fixed", "released", "verified", "wontfix"];

pub const AUTONOMY: &[&str] = &["inform", "propose", "act_with_approval", "act"];
pub const MOVE_STATES: &[&str] = &["requested", "accepted", "in-progress", "done", "cancelled"];
pub const PRIORITIES: &[&str] = &["P1", "P2", "P3"];
const LINK_SCHEMES: &[&str] = &[
    "vscode",
    "vscode-insiders",
    "cursor",
    "windsurf",
    "code-oss",
];

const MESSAGE_FIELDS: &[&str] = &[
    "protocol",
    "schema_version",
    "message_id",
    "thread_id",
    "in_reply_to",
    "sequence",
    "created_at",
    "from",
    "to",
    "type",
    "priority",
    "requires_approval",
    "expires_at",
    "project",
    "references",
    "attachments",
    "payload",
];

/// Whether `t` is a type this store accepts (v1 or v2).
pub fn known_type(t: &str) -> bool {
    V1_TYPES.contains(&t) || V2_TYPES.contains(&t)
}

/// Required payload fields per type.
pub fn required_payload(t: &str) -> &'static [&'static str] {
    match t {
        "hello" => &["capabilities", "limits"],
        "task.request" => &[
            "task_id",
            "title",
            "goal",
            "acceptance_criteria",
            "autonomy",
        ],
        "task.accept" => &["task_id"],
        "task.decline" => &["task_id", "reason"],
        "task.progress" => &["task_id", "summary"],
        "task.result" => &["task_id", "status", "summary", "evidence"],
        "task.fail" | "task.cancel" => &["task_id", "reason"],
        "finding.report" => &["finding_id", "title", "severity", "summary"],
        "finding.status" => &["finding_id", "state"],
        "question.ask" => &["question"],
        "question.answer" => &["answer"],
        "context.share" => &["summary"],
        "handoff" => &["summary", "next_steps"],
        "approval.grant" => &["message_id"],
        "approval.deny" => &["message_id", "reason"],
        "task.move" => &["task_id", "state"],
        _ => &[],
    }
}

fn all_of(s: &str, ok: impl Fn(char) -> bool) -> bool {
    s.chars().all(ok)
}

fn lower_alnum(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

/// `^[a-z]+-[0-9]{8}T[0-9]{6}Z-[a-z0-9]{4,}$`
pub fn is_message_id(s: &str) -> bool {
    let mut parts = s.splitn(3, '-');
    let (Some(sender), Some(stamp), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !sender.is_empty()
        && all_of(sender, |c| c.is_ascii_lowercase())
        && is_stamp(stamp)
        && rest.len() >= 4
        && all_of(rest, lower_alnum)
}

/// `[0-9]{8}T[0-9]{6}Z`
fn is_stamp(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 16
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'T'
        && b[9..15].iter().all(u8::is_ascii_digit)
        && b[15] == b'Z'
}

/// `^[A-Za-z0-9._-]+$`
pub fn is_thread_id(s: &str) -> bool {
    !s.is_empty()
        && all_of(s, |c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
        })
}

/// `^[a-z][a-z0-9-]*$`
pub fn is_agent_id(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && all_of(chars.as_str(), |c| lower_alnum(c) || c == '-')
}

/// An agent id that can start a message id: `^[a-z]+$`.
pub fn can_send(agent: &str) -> bool {
    !agent.is_empty() && all_of(agent, |c| c.is_ascii_lowercase())
}

/// `<prefix>-NNN` with exactly three digits (`T-001`, `F-012`).
fn is_numbered(s: &str, prefix: &str) -> bool {
    s.strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|n| n.len() == 3 && all_of(n, |c| c.is_ascii_digit()))
}

pub fn is_task_id(s: &str) -> bool {
    is_numbered(s, "T")
}

/// `F-NNN`; a `finding.status` also accepts more digits (`F-1000`).
fn is_finding_id_v2(s: &str) -> bool {
    s.strip_prefix("F-")
        .is_some_and(|n| n.len() >= 3 && all_of(n, |c| c.is_ascii_digit()))
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && all_of(s, |c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn is_link(s: &str) -> bool {
    LINK_SCHEMES.iter().any(|scheme| {
        s.strip_prefix(scheme)
            .and_then(|r| r.strip_prefix("://"))
            .is_some_and(|r| !r.is_empty() && !r.chars().any(char::is_whitespace))
    })
}

/// A date-time as the v1 files write it (RFC 3339).
pub fn is_date_time(s: &str) -> bool {
    chrono::DateTime::parse_from_rfc3339(s).is_ok()
}

/// Collects the problems of one message, in the v1 validator's wording.
struct Check<'a> {
    errors: &'a mut Vec<String>,
}

impl Check<'_> {
    fn err(&mut self, msg: String) {
        self.errors.push(msg);
    }

    fn string(&mut self, obj: &Map<String, Value>, key: &str, where_: &str) -> Option<String> {
        match obj.get(key) {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => {
                self.err(format!("{where_}\"{key}\" must be a string"));
                None
            }
        }
    }

    fn closed(&mut self, obj: &Map<String, Value>, allowed: &[&str], where_: &str) {
        for key in obj.keys() {
            if !allowed.contains(&key.as_str()) {
                self.err(format!("{where_}unknown field \"{key}\""));
            }
        }
    }

    fn required(&mut self, obj: &Map<String, Value>, keys: &[&str], where_: &str) {
        for key in keys {
            if !obj.contains_key(*key) {
                self.err(format!("{where_}missing \"{key}\""));
            }
        }
    }

    fn object<'v>(&mut self, v: &'v Value, key: &str) -> Option<&'v Map<String, Value>> {
        let o = v.as_object();
        if o.is_none() {
            self.err(format!("\"{key}\" must be an object"));
        }
        o
    }

    fn party(&mut self, v: &Value, key: &str) {
        let Some(obj) = self.object(v, key) else {
            return;
        };
        let where_ = format!("{key}.");
        self.required(obj, &["agent"], &where_);
        self.closed(obj, &["agent", "host", "ax_session"], &where_);
        if let Some(agent) = self.string(obj, "agent", &where_) {
            if !is_agent_id(&agent) {
                self.err(format!(
                    "{where_}\"agent\" does not match ^[a-z][a-z0-9-]*$"
                ));
            }
        }
        self.string(obj, "host", &where_);
        self.string(obj, "ax_session", &where_);
    }

    fn string_array(&mut self, obj: &Map<String, Value>, key: &str, where_: &str) {
        self.patterned_array(obj, key, where_, None);
    }

    fn patterned_array(
        &mut self,
        obj: &Map<String, Value>,
        key: &str,
        where_: &str,
        pattern: Option<Pattern<'_>>,
    ) {
        let Some(v) = obj.get(key) else {
            return;
        };
        let Some(items) = v.as_array() else {
            self.err(format!("{where_}\"{key}\" must be an array"));
            return;
        };
        for (i, item) in items.iter().enumerate() {
            match (item.as_str(), pattern) {
                (None, _) => self.err(format!("{where_}{key}[{i}] must be a string")),
                (Some(s), Some((text, ok))) if !ok(s) => {
                    self.err(format!("{where_}{key}[{i}] does not match {text}"))
                }
                _ => {}
            }
        }
    }

    fn references(&mut self, v: &Value) {
        let Some(obj) = self.object(v, "references") else {
            return;
        };
        let w = "references.";
        self.closed(
            obj,
            &[
                "findings",
                "tasks",
                "files",
                "ax_sessions",
                "session_links",
                "ax_memories",
                "spec_id",
                "plan_id",
                "work_item",
                "pull_request",
                "commits",
                "urls",
            ],
            w,
        );
        self.patterned_array(
            obj,
            "findings",
            w,
            Some(("^F-[0-9]{3}$", |s| is_numbered(s, "F"))),
        );
        self.patterned_array(obj, "tasks", w, Some(("^T-[0-9]{3}$", is_task_id)));
        for key in ["files", "ax_sessions", "ax_memories", "commits", "urls"] {
            self.string_array(obj, key, w);
        }
        for key in ["spec_id", "plan_id", "work_item", "pull_request"] {
            self.string(obj, key, w);
        }
        if let Some(links) = obj.get("session_links") {
            let Some(items) = links.as_array() else {
                self.err(format!("{w}\"session_links\" must be an array"));
                return;
            };
            for (i, item) in items.iter().enumerate() {
                let where_ = format!("{w}session_links[{i}].");
                let Some(link) = item.as_object() else {
                    self.err(format!("{where_} must be an object"));
                    continue;
                };
                self.required(link, &["id"], &where_);
                self.closed(link, &["id", "link", "vendor", "label"], &where_);
                self.string(link, "id", &where_);
                self.string(link, "vendor", &where_);
                self.string(link, "label", &where_);
                if let Some(l) = self.string(link, "link", &where_) {
                    if !is_link(&l) {
                        self.err(format!(
                            "{where_}\"link\" does not match an IDE scheme (vscode, vscode-insiders, cursor, windsurf, code-oss)"
                        ));
                    }
                }
            }
        }
    }

    fn attachments(&mut self, v: &Value) {
        let Some(items) = v.as_array() else {
            self.err("\"attachments\" must be an array".into());
            return;
        };
        for (i, item) in items.iter().enumerate() {
            let where_ = format!("attachments[{i}].");
            let Some(att) = item.as_object() else {
                self.err(format!("{where_} must be an object"));
                continue;
            };
            self.required(att, &["path", "sha256"], &where_);
            self.closed(
                att,
                &["path", "sha256", "media_type", "description"],
                &where_,
            );
            self.string(att, "path", &where_);
            self.string(att, "media_type", &where_);
            self.string(att, "description", &where_);
            if let Some(sha) = self.string(att, "sha256", &where_) {
                if !is_sha256(&sha) {
                    self.err(format!(
                        "{where_}\"sha256\" does not match ^[a-f0-9]{{64}}$"
                    ));
                }
            }
        }
    }
}

/// Whether the message must carry v1's per-sender `sequence`. A v1 file has
/// it; a v2 message gets its order from the store instead.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sequence {
    Required,
    Optional,
}

/// The problems of one message; empty when it is valid. `known_agent` says
/// whether an agent id is registered (`None`: every id is accepted).
pub fn check_message(
    m: &Value,
    sequence: Sequence,
    known_agent: Option<&dyn Fn(&str) -> bool>,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut c = Check {
        errors: &mut errors,
    };
    let Some(obj) = m.as_object() else {
        c.err("a message is a JSON object".into());
        return errors;
    };
    let mut required = vec![
        "protocol",
        "schema_version",
        "message_id",
        "thread_id",
        "created_at",
        "from",
        "to",
        "type",
        "payload",
    ];
    if sequence == Sequence::Required {
        required.push("sequence");
    }
    c.required(obj, &required, "");
    c.closed(obj, MESSAGE_FIELDS, "");

    if obj.get("protocol").is_some_and(|p| p != "ax.bridge") {
        c.err("\"protocol\" must be \"ax.bridge\"".into());
    }
    if obj.get("schema_version").is_some_and(|v| v != 1) {
        c.err("\"schema_version\" must be 1".into());
    }
    let message_id = c.string(obj, "message_id", "");
    if let Some(id) = &message_id {
        if !is_message_id(id) {
            c.err("\"message_id\" does not match ^[a-z]+-[0-9]{8}T[0-9]{6}Z-[a-z0-9]{4,}$".into());
        }
    }
    if let Some(t) = c.string(obj, "thread_id", "") {
        if !is_thread_id(&t) {
            c.err("\"thread_id\" does not match ^[A-Za-z0-9._-]+$".into());
        }
    }
    c.string(obj, "in_reply_to", "");
    if let Some(s) = obj.get("sequence") {
        // JSON has one number type: `16.0` is an integer to the v1 validator too.
        let whole = s.is_u64() || s.as_f64().is_some_and(|f| f >= 0.0 && f.fract() == 0.0);
        if !whole {
            c.err("\"sequence\" must be an integer of at least 0".into());
        }
    }
    for key in ["created_at", "expires_at"] {
        if let Some(t) = c.string(obj, key, "") {
            if !is_date_time(&t) {
                c.err(format!("\"{key}\" is not a date-time"));
            }
        }
    }
    for key in ["from", "to"] {
        if let Some(v) = obj.get(key) {
            c.party(v, key);
        }
    }
    let kind = c.string(obj, "type", "");
    if let Some(t) = &kind {
        if !known_type(t) {
            c.err(format!(
                "\"type\" must be one of {}",
                V1_TYPES
                    .iter()
                    .chain(V2_TYPES)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    if let Some(p) = c.string(obj, "priority", "") {
        if !PRIORITIES.contains(&p.as_str()) {
            c.err("\"priority\" must be one of P1, P2, P3".into());
        }
    }
    if obj
        .get("requires_approval")
        .is_some_and(|v| !v.is_boolean())
    {
        c.err("\"requires_approval\" must be a boolean".into());
    }
    if let Some(v) = obj.get("project") {
        if let Some(project) = c.object(v, "project") {
            c.closed(project, &["root", "ax_project_id"], "project.");
            c.string(project, "root", "project.");
            c.string(project, "ax_project_id", "project.");
        }
    }
    if let Some(v) = obj.get("references") {
        c.references(v);
    }
    if let Some(v) = obj.get("attachments") {
        c.attachments(v);
    }

    let from = obj
        .get("from")
        .and_then(|f| f.get("agent"))
        .and_then(Value::as_str);
    let to = obj
        .get("to")
        .and_then(|f| f.get("agent"))
        .and_then(Value::as_str);
    if let Some(known) = known_agent {
        if let Some(a) = from.filter(|a| !known(a)) {
            c.err(format!("from.agent \"{a}\" is not in mailbox/agents.json"));
        }
        if let Some(a) = to.filter(|a| *a != "any" && !known(a)) {
            c.err(format!("to.agent \"{a}\" is not in mailbox/agents.json"));
        }
    }
    if let (Some(id), Some(agent)) = (&message_id, from) {
        if !id.starts_with(&format!("{agent}-")) {
            c.err("message_id must start with the sender".into());
        }
    }

    let payload = match obj.get("payload") {
        Some(Value::Object(p)) => Some(p),
        Some(_) => {
            c.err("\"payload\" must be an object".into());
            None
        }
        None => None,
    };
    let Some(t) = kind.as_deref() else {
        return errors;
    };
    let empty = Map::new();
    let p = payload.unwrap_or(&empty);
    for key in required_payload(t) {
        if !p.contains_key(*key) {
            c.err(format!("payload of {t} needs \"{key}\""));
        }
    }
    let text = |key: &str| p.get(key).and_then(Value::as_str);
    if t == "task.request"
        && payload.is_some()
        && !text("autonomy").is_some_and(|a| AUTONOMY.contains(&a))
    {
        c.err("payload.autonomy must be inform, propose, act_with_approval or act".into());
    }
    if t == "task.result"
        && payload.is_some()
        && !matches!(text("status"), Some("done" | "partial"))
    {
        c.err("payload.status must be done or partial".into());
    }
    if let Some(task) = p.get("task_id") {
        if !task.as_str().is_some_and(is_task_id) {
            c.err("payload.task_id must be T-NNN".into());
        }
    }
    if t.starts_with("approval.") && from.is_some_and(|a| a != "user") {
        c.err(format!("{t} may only come from the user"));
    }
    if t == "task.move" {
        if from.is_some_and(|a| a != "user") {
            c.err("task.move may only come from the user".into());
        }
        if payload.is_some() && !text("state").is_some_and(|s| MOVE_STATES.contains(&s)) {
            c.err(
                "payload.state must be requested, accepted, in-progress, done or cancelled".into(),
            );
        }
    }
    if t == "finding.status" {
        if p.contains_key("finding_id") && !text("finding_id").is_some_and(is_finding_id_v2) {
            c.err("payload.finding_id must be F-NNN".into());
        }
        if p.contains_key("state") && !text("state").is_some_and(|s| FINDING_STATES.contains(&s)) {
            c.err("payload.state must be triaged, fixed, released, verified or wontfix".into());
        }
        for key in ["version", "pull_request", "reason"] {
            if p.get(key).is_some_and(|v| !v.is_string()) {
                c.err(format!("payload.{key} must be a string"));
            }
        }
    }
    errors
}

/// The problems of one v1 receipt file; empty when it is valid.
pub fn check_receipt(r: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    let mut c = Check {
        errors: &mut errors,
    };
    let Some(obj) = r.as_object() else {
        c.err("a receipt is a JSON object".into());
        return errors;
    };
    c.required(
        obj,
        &[
            "protocol",
            "schema_version",
            "message_id",
            "agent",
            "read_at",
        ],
        "",
    );
    c.closed(
        obj,
        &[
            "protocol",
            "schema_version",
            "message_id",
            "agent",
            "read_at",
            "note",
        ],
        "",
    );
    if obj
        .get("protocol")
        .is_some_and(|p| p != "ax.bridge.receipt")
    {
        c.err("\"protocol\" must be \"ax.bridge.receipt\"".into());
    }
    if obj.get("schema_version").is_some_and(|v| v != 1) {
        c.err("\"schema_version\" must be 1".into());
    }
    c.string(obj, "message_id", "");
    c.string(obj, "note", "");
    if let Some(a) = c.string(obj, "agent", "") {
        if !is_agent_id(&a) {
            c.err("\"agent\" does not match ^[a-z][a-z0-9-]*$".into());
        }
    }
    if let Some(t) = c.string(obj, "read_at", "") {
        if !is_date_time(&t) {
            c.err("\"read_at\" is not a date-time".into());
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request() -> Value {
        json!({
            "protocol": "ax.bridge",
            "schema_version": 1,
            "message_id": "copilot-20261214T151500Z-a1b2",
            "thread_id": "T-001",
            "sequence": 0,
            "created_at": "2026-12-14T15:15:00Z",
            "from": {"agent": "copilot"},
            "to": {"agent": "claude"},
            "type": "task.request",
            "priority": "P1",
            "payload": {
                "task_id": "T-001",
                "title": "t",
                "goal": "g",
                "acceptance_criteria": ["a"],
                "autonomy": "propose"
            }
        })
    }

    #[test]
    fn a_valid_v1_request_passes() {
        assert!(check_message(&request(), Sequence::Required, None).is_empty());
    }

    #[test]
    fn id_patterns_match_the_v1_schema() {
        assert!(is_message_id("claude-20261216T155808Z-754k"));
        assert!(!is_message_id("claude-code-20261216T155808Z-754k"));
        assert!(!is_message_id("claude-20261216T155808Z-75"));
        assert!(!is_message_id("Claude-20261216T155808Z-754k"));
        assert!(is_thread_id("triage-2026-12-16"));
        assert!(!is_thread_id("a b"));
        assert!(is_agent_id("claude-code"));
        assert!(!is_agent_id("9x"));
        assert!(is_task_id("T-004") && !is_task_id("T-04") && !is_task_id("T-0004"));
        assert!(is_link("vscode://agents/x") && !is_link("https://x"));
    }

    #[test]
    fn missing_unknown_and_wrong_fields_are_reported() {
        let mut m = request();
        m.as_object_mut().unwrap().remove("sequence");
        m["extra"] = json!(1);
        m["priority"] = json!("P9");
        m["payload"]["autonomy"] = json!("whatever");
        let errors = check_message(&m, Sequence::Required, None);
        let all = errors.join("\n");
        assert!(all.contains("missing \"sequence\""), "{all}");
        assert!(all.contains("unknown field \"extra\""), "{all}");
        assert!(all.contains("\"priority\" must be one of"), "{all}");
        assert!(all.contains("payload.autonomy"), "{all}");
        assert!(check_message(&m, Sequence::Optional, None)
            .iter()
            .all(|e| !e.contains("sequence")));
    }

    #[test]
    fn sender_prefix_task_id_and_registration_are_checked() {
        let mut m = request();
        m["from"]["agent"] = json!("claude");
        m["payload"]["task_id"] = json!("T-1");
        let known = |a: &str| a == "claude";
        let errors = check_message(&m, Sequence::Required, Some(&known)).join("\n");
        assert!(errors.contains("must start with the sender"), "{errors}");
        assert!(errors.contains("payload.task_id must be T-NNN"), "{errors}");
        assert!(!errors.contains("to.agent \"claude\""), "{errors}");
        let unknown = |_: &str| false;
        let errors = check_message(&request(), Sequence::Required, Some(&unknown)).join("\n");
        assert!(
            errors.contains("from.agent \"copilot\" is not in"),
            "{errors}"
        );
    }

    #[test]
    fn user_only_types_must_come_from_the_user() {
        let mut m = request();
        m["type"] = json!("approval.grant");
        m["payload"] = json!({"message_id": "copilot-20261214T151500Z-a1b2"});
        let errors = check_message(&m, Sequence::Required, None).join("\n");
        assert!(errors.contains("approval.grant may only come from the user"));
        m["type"] = json!("task.move");
        m["payload"] = json!({"task_id": "T-001", "state": "sideways"});
        let errors = check_message(&m, Sequence::Required, None).join("\n");
        assert!(errors.contains("task.move may only come from the user"));
        assert!(errors.contains("payload.state must be requested"));
    }

    #[test]
    fn finding_status_is_a_v2_type_with_its_own_rules() {
        let mut m = request();
        m["type"] = json!("finding.status");
        m["thread_id"] = json!("F-003");
        m["payload"] = json!({"finding_id": "F-003", "state": "released", "version": "2026.13.8"});
        assert!(check_message(&m, Sequence::Required, None).is_empty());
        m["payload"] = json!({"finding_id": "X-3", "state": "done", "reason": 4});
        let errors = check_message(&m, Sequence::Required, None).join("\n");
        assert!(
            errors.contains("payload.finding_id must be F-NNN"),
            "{errors}"
        );
        assert!(errors.contains("payload.state must be triaged"), "{errors}");
        assert!(
            errors.contains("payload.reason must be a string"),
            "{errors}"
        );
        m["payload"] = json!({});
        let errors = check_message(&m, Sequence::Required, None).join("\n");
        assert!(errors.contains("payload of finding.status needs \"finding_id\""));
        assert!(!V1_TYPES.contains(&"finding.status"));
    }

    #[test]
    fn references_and_attachments_follow_the_schema() {
        let mut m = request();
        m["references"] = json!({
            "findings": ["F-1"],
            "session_links": [{"id": "x", "link": "https://nope"}],
            "nope": 1
        });
        m["attachments"] = json!([{"path": "a", "sha256": "xyz"}]);
        let errors = check_message(&m, Sequence::Required, None).join("\n");
        assert!(
            errors.contains("references.findings[0] does not match"),
            "{errors}"
        );
        assert!(errors.contains("\"link\" does not match"), "{errors}");
        assert!(
            errors.contains("references.unknown field \"nope\""),
            "{errors}"
        );
        assert!(errors.contains("attachments[0].\"sha256\""), "{errors}");
    }

    #[test]
    fn receipts_are_checked() {
        let ok = json!({"protocol": "ax.bridge.receipt", "schema_version": 1,
            "message_id": "copilot-20261214T151500Z-a1b2", "agent": "claude",
            "read_at": "2026-12-14T15:20:00Z"});
        assert!(check_receipt(&ok).is_empty());
        let bad =
            json!({"protocol": "x", "schema_version": 1, "agent": "Claude", "read_at": "never"});
        let errors = check_receipt(&bad).join("\n");
        assert!(errors.contains("missing \"message_id\""));
        assert!(errors.contains("\"protocol\" must be"));
        assert!(errors.contains("\"agent\" does not match"));
        assert!(errors.contains("\"read_at\" is not a date-time"));
    }
}

//! The bridge actions `ax bridge <action>` and `ax_bridge` share: one
//! function per action, one JSON answer with a `text` rendering. The CLI prints
//! `text` (or the JSON with `--json`); the MCP tool returns the JSON.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde_json::{json, Value};
use sqlx::SqlitePool;

use super::folder::{self, ExportFilter};
use super::store::{self, Origin, Stored, Writer};
use super::validate::{self, USER_ONLY_TYPES};

/// Every action, in the order the docs list them.
pub const ACTIONS: &[&str] = &[
    "send", "inbox", "read", "ack", "thread", "tasks", "findings", "export", "import", "push",
    "pull",
];

/// Actions that talk to the user's ax remote server. [`run`] does not run
/// them: the caller resolves the server and its credential first
/// ([`super::remote`]).
pub const REMOTE_ACTIONS: &[&str] = &["push", "pull"];

/// Actions that change nothing in the store.
pub const READ_ACTIONS: &[&str] = &["inbox", "thread", "tasks", "findings"];

/// Who is calling, as names to try in order: for MCP the client's
/// `clientInfo.name` then `AX_AGENT`; for the CLI `--agent` then `AX_AGENT`.
#[derive(Clone, Debug, Default)]
pub struct Identity {
    pub names: Vec<String>,
    /// The host the sender writes from (v1 `from.host`), e.g. `claude-code`.
    pub host: Option<String>,
    /// The caller's ax session (`--session` / `AX_SESSION`, or the MCP chat).
    /// A sent message carries it as `from.ax_session`, the thread records it,
    /// and task messages follow it with a durable task (see [`super::tasks`]).
    pub session: Option<String>,
}

fn env_agent() -> Option<String> {
    std::env::var("AX_AGENT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

impl Identity {
    /// The CLI: `--agent`, else `AX_AGENT`.
    pub fn cli(flag: Option<&str>) -> Self {
        Self {
            names: flag
                .map(str::to_string)
                .into_iter()
                .chain(env_agent())
                .collect(),
            host: None,
            session: None,
        }
    }

    /// The same caller, writing from ax session `session` (ignored when blank).
    pub fn in_session(mut self, session: Option<&str>) -> Self {
        self.session = session
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 200)
            .map(str::to_string);
        self
    }

    /// An MCP call: the client's `clientInfo.name`, else `AX_AGENT`.
    pub fn mcp(client: Option<&str>) -> Self {
        let client = client.map(str::trim).filter(|c| !c.is_empty());
        Self {
            names: client
                .map(str::to_string)
                .into_iter()
                .chain(env_agent())
                .collect(),
            host: client.map(str::to_string),
            session: None,
        }
    }

    /// The bridge agent id, or `None` when no name resolves.
    pub async fn resolve(&self, pool: &SqlitePool) -> Result<Option<String>, String> {
        if self.names.is_empty() {
            return Ok(None);
        }
        let registry = store::agents(pool).await?;
        Ok(self
            .names
            .iter()
            .find_map(|n| super::resolve_agent(&registry, n)))
    }

    async fn agent(&self, pool: &SqlitePool) -> Result<String, String> {
        self.resolve(pool).await?.ok_or_else(|| {
            "no agent: pass --agent <name> or set AX_AGENT (over MCP the client's name is used)"
                .to_string()
        })
    }
}

fn arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn limit(args: &Value, default: i64) -> i64 {
    args.get("limit")
        .and_then(Value::as_i64)
        .map_or(default, |n| n.clamp(1, 1000))
}

fn clip(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= max {
        return s;
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// One line about a message: its title, summary, question or state.
pub fn title_of(m: &Stored) -> String {
    let p = |k: &str| m.payload(k);
    let text = match m.kind() {
        "finding.status" => format!(
            "{} {}{}",
            p("finding_id").unwrap_or("?"),
            p("state").unwrap_or("?"),
            p("version").map(|v| format!(" in {v}")).unwrap_or_default()
        ),
        "task.move" => format!(
            "{} moved to {}",
            p("task_id").unwrap_or("?"),
            p("state").unwrap_or("?")
        ),
        "approval.grant" => format!("approved {}", p("message_id").unwrap_or("?")),
        "approval.deny" => format!("denied {}", p("message_id").unwrap_or("?")),
        "task.accept" => p("plan").unwrap_or("accepted").to_string(),
        _ => [
            "title", "summary", "question", "answer", "reason", "goal", "plan", "note",
        ]
        .iter()
        .find_map(|k| p(k))
        .unwrap_or("")
        .to_string(),
    };
    clip(&text, 90)
}

fn summary(m: &Stored) -> Value {
    json!({
        "seq": m.seq,
        "messageId": m.id(),
        "threadId": m.thread(),
        "type": m.kind(),
        "priority": m.priority(),
        "from": m.from(),
        "to": m.to(),
        "createdAt": m.text("created_at"),
        "title": title_of(m),
        "requiresApproval": m.envelope.get("requires_approval").and_then(Value::as_bool) == Some(true),
        "origin": m.origin,
    })
}

/// A message named by its id, or by its store number (`82` or `#82`).
async fn find(pool: &SqlitePool, key: &str) -> Result<Stored, String> {
    let key = key.trim();
    if let Ok(seq) = key.trim_start_matches('#').parse::<i64>() {
        let found = store::list(
            pool,
            &store::Query {
                since: Some(seq - 1),
                thread: None,
                limit: Some(1),
            },
        )
        .await?
        .into_iter()
        .find(|m| m.seq == seq);
        return found.ok_or_else(|| format!("no message #{seq}"));
    }
    store::get(pool, key)
        .await?
        .ok_or_else(|| format!("no message {key}"))
}

/// Runs one action. `project_root` fills `project.root` of a sent message.
pub async fn run(
    pool: &SqlitePool,
    action: &str,
    args: &Value,
    who: &Identity,
    project_root: Option<&Path>,
) -> Result<Value, String> {
    match action {
        "send" => send(pool, args, who, project_root).await,
        "inbox" => inbox(pool, args, who).await,
        "read" => read(pool, args, who).await,
        "ack" => ack(pool, args, who).await,
        "thread" => thread(pool, args).await,
        "tasks" => tasks(pool).await,
        "findings" => findings(pool).await,
        "export" => {
            let target = arg(args, "target").ok_or("export needs a target (.zip or folder)")?;
            let filter = ExportFilter {
                since: args.get("since").and_then(Value::as_i64),
                thread: arg(args, "thread").map(str::to_string),
            };
            folder::export(pool, Path::new(target), &filter).await
        }
        "import" => {
            let source = arg(args, "source").ok_or("import needs a source (.zip or folder)")?;
            folder::import(pool, Path::new(source)).await
        }
        "push" | "pull" => Err(format!(
            "{action} talks to the ax remote server; it runs through ax bridge {action} or ax_bridge"
        )),
        other => Err(format!(
            "unknown action {other}; one of {}",
            ACTIONS.join(", ")
        )),
    }
}

/// The next free task id: one above the highest `T-NNN` in the store.
async fn next_task_id(pool: &SqlitePool) -> Result<String, String> {
    let ids: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT json_extract(payload, '$.task_id') FROM ax_bridge_message
         WHERE json_extract(payload, '$.task_id') IS NOT NULL",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("bridge store: {e}"))?;
    let max = ids
        .iter()
        .flatten()
        .filter_map(|id| id.strip_prefix("T-")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    Ok(format!("T-{:03}", max + 1))
}

/// Task messages that answer a `task.request`: sent only when the request is in the store.
const TASK_FOLLOW_UPS: &[&str] = &[
    "task.accept",
    "task.progress",
    "task.result",
    "task.fail",
    "task.decline",
    "task.cancel",
];

/// Whether the store holds a `task.request` for `task_id`.
async fn task_requested(pool: &SqlitePool, task_id: &str) -> Result<bool, String> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM ax_bridge_message
         WHERE type = 'task.request' AND json_extract(payload, '$.task_id') = ? LIMIT 1",
    )
    .bind(task_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("bridge store: {e}"))?;
    Ok(found.is_some())
}

async fn send(
    pool: &SqlitePool,
    args: &Value,
    who: &Identity,
    project_root: Option<&Path>,
) -> Result<Value, String> {
    let kind = arg(args, "type").ok_or("send needs a type (task.request, context.share, ...)")?;
    if USER_ONLY_TYPES.contains(&kind) {
        return Err(store::refusal(kind));
    }
    if !validate::known_type(kind) {
        return Err(format!("unknown type {kind}"));
    }
    let agent = who.agent(pool).await?;
    if !validate::can_send(&agent) {
        return Err(format!(
            "agent id \"{agent}\" cannot start a message id (letters a-z only); register the agent in agents.json with ax_agent, or pass --agent"
        ));
    }
    let to = arg(args, "to").ok_or("send needs to (an agent id, or any)")?;
    let registry = store::agents(pool).await?;
    if to != "any" && !registry.is_empty() && !registry.iter().any(|a| a.id == to) {
        let known: Vec<&str> = registry.iter().map(|a| a.id.as_str()).collect();
        return Err(format!(
            "to.agent \"{to}\" is not registered; known: {}, or any",
            known.join(", ")
        ));
    }
    let mut payload = match args.get("payload") {
        None | Some(Value::Null) => json!({}),
        Some(Value::Object(o)) => Value::Object(o.clone()),
        Some(Value::String(s)) => {
            serde_json::from_str(s).map_err(|e| format!("payload is not JSON: {e}"))?
        }
        Some(_) => return Err("payload must be a JSON object".into()),
    };
    if kind == "task.request" && payload.get("task_id").is_none() {
        payload["task_id"] = json!(next_task_id(pool).await?);
    }
    let reply_to = arg(args, "inReplyTo");
    let parent = match reply_to {
        Some(id) => Some(
            store::get(pool, id)
                .await?
                .ok_or_else(|| format!("in_reply_to {id} does not exist"))?,
        ),
        None => None,
    };
    let message_id = super::new_message_id(&agent);
    let thread = arg(args, "thread")
        .map(str::to_string)
        .or_else(|| {
            let id = payload
                .get("task_id")
                .or_else(|| payload.get("finding_id"))
                .and_then(Value::as_str)?;
            Some(id.to_string())
        })
        .or_else(|| parent.as_ref().map(|p| p.thread().to_string()))
        // A message that starts a conversation (a question, shared context, a
        // hello) opens its own thread, named after the message.
        .or_else(|| (!kind.starts_with("task.")).then(|| message_id.clone()))
        .ok_or("send needs a thread (or a task_id, a finding_id or inReplyTo to take it from)")?;
    if TASK_FOLLOW_UPS.contains(&kind) {
        let task_id = payload
            .get("task_id")
            .and_then(Value::as_str)
            .unwrap_or(&thread);
        if !task_requested(pool, task_id).await? {
            return Err(format!(
                "{kind} names task {task_id}, but this store has no task.request for it; \
                 import or pull the request first (ax bridge import, ax bridge pull)"
            ));
        }
    }

    let mut envelope = json!({
        "protocol": "ax.bridge",
        "schema_version": 1,
        "message_id": message_id,
        "thread_id": thread,
        "created_at": store::now_rfc3339(),
        "from": { "agent": agent },
        "to": { "agent": to },
        "type": kind,
        "priority": arg(args, "priority").unwrap_or("P2"),
        "payload": payload,
    });
    if let Some(host) = &who.host {
        envelope["from"]["host"] = json!(host);
    }
    if let Some(session) = &who.session {
        envelope["from"]["ax_session"] = json!(session);
    }
    if let Some(id) = reply_to {
        envelope["in_reply_to"] = json!(id);
    }
    if args.get("requiresApproval").and_then(Value::as_bool) == Some(true) {
        envelope["requires_approval"] = json!(true);
    }
    if let Some(t) = arg(args, "expiresAt") {
        envelope["expires_at"] = json!(t);
    }
    if let Some(root) = project_root {
        envelope["project"] = json!({ "root": root.display().to_string() });
    }
    if let Some(refs) = args.get("references").filter(|r| !r.is_null()) {
        envelope["references"] = match refs {
            Value::String(s) => {
                serde_json::from_str(s).map_err(|e| format!("references is not JSON: {e}"))?
            }
            other => other.clone(),
        };
    }
    // Check the envelope before any attachment is copied.
    let errors = validate::check_message(&envelope, validate::Sequence::Optional, None);
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    let mut attachments = Vec::new();
    for item in args
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let file = item
            .get("file")
            .and_then(Value::as_str)
            .or_else(|| item.as_str())
            .ok_or("an attachment needs file (a local path)")?;
        match super::store_attachment(
            &message_id,
            Path::new(file),
            None,
            item.get("description").and_then(Value::as_str),
            item.get("mediaType").and_then(Value::as_str),
        ) {
            Ok(entry) => attachments.push(entry),
            Err(e) => {
                super::drop_orphan_attachments(pool, &message_id).await;
                return Err(e);
            }
        }
    }
    if !attachments.is_empty() {
        envelope["attachments"] = json!(attachments);
    }
    let stored = match store::insert_message(pool, envelope, Origin::Local, Writer::Agent).await {
        Ok(stored) => stored,
        Err(e) => {
            super::drop_orphan_attachments(pool, &message_id).await;
            return Err(e);
        }
    };
    let task = stored
        .payload("task_id")
        .map(|t| format!(" ({t})"))
        .unwrap_or_default();
    let root = project_root.map(|p| p.display().to_string());
    let mut durable = Value::Null;
    if let Some(session) = &who.session {
        store::record_session(
            pool,
            stored.thread(),
            &agent,
            session,
            root.as_deref(),
            stored.seq,
        )
        .await?;
        durable = super::tasks::follow(pool, &stored, &agent, session, project_root).await;
    }
    let durable_line = durable
        .get("text")
        .and_then(Value::as_str)
        .map(|t| format!("\n{t}"))
        .unwrap_or_default();
    Ok(json!({
        "session": who.session,
        "durableTask": durable,
        "messageId": stored.id(),
        "seq": stored.seq,
        "threadId": stored.thread(),
        "type": stored.kind(),
        "from": stored.from(),
        "to": stored.to(),
        "taskId": stored.payload("task_id"),
        "attachments": attachments.len(),
        "text": format!(
            "Sent {}{task} to {} as #{} {} in thread {}",
            stored.kind(),
            stored.to(),
            stored.seq,
            stored.id(),
            stored.thread()
        ) + &durable_line,
    }))
}

fn message_line(m: &Stored) -> String {
    format!(
        "  #{:<4} {}  {:<15} {:<12} {:<8} {}",
        m.seq,
        m.priority(),
        m.kind(),
        clip(m.thread(), 12),
        m.from(),
        title_of(m)
    )
}

async fn inbox(pool: &SqlitePool, args: &Value, who: &Identity) -> Result<Value, String> {
    let agent = who.agent(pool).await?;
    let total = store::unread_count(pool, &agent).await?;
    let messages = store::unread(pool, &agent, Some(limit(args, 50))).await?;
    let mut text = if total == 0 {
        format!("No unread messages for {agent}.")
    } else {
        format!("{agent}: {total} unread, P1 first\n  #     pri type            thread       from     title")
    };
    for m in &messages {
        text.push('\n');
        text.push_str(&message_line(m));
    }
    if total > messages.len() as i64 {
        text.push_str(&format!("\n  … {} more", total - messages.len() as i64));
    }
    if total > 0 {
        text.push_str(
            "\nOpen one with ax bridge read <#seq|message id>; ax bridge ack --all marks all read.",
        );
    }
    Ok(json!({
        "agent": agent,
        "unread": total,
        "messages": messages.iter().map(summary).collect::<Vec<_>>(),
        "text": text,
    }))
}

async fn readers(pool: &SqlitePool, id: &str) -> Result<Vec<String>, String> {
    Ok(store::receipts(pool, Some(id))
        .await?
        .into_iter()
        .map(|r| r.agent)
        .collect())
}

async fn read(pool: &SqlitePool, args: &Value, who: &Identity) -> Result<Value, String> {
    let agent = who.agent(pool).await?;
    let message = match arg(args, "message") {
        Some(key) => find(pool, key).await?,
        None => match store::unread(pool, &agent, Some(1))
            .await?
            .into_iter()
            .next()
        {
            Some(m) => m,
            None => {
                return Ok(json!({
                    "agent": agent,
                    "message": null,
                    "text": format!("No unread messages for {agent}."),
                }))
            }
        },
    };
    let new = store::insert_receipt(pool, message.id(), &agent, None, None, Origin::Local).await?;
    let read_by = readers(pool, message.id()).await?;
    let files: Vec<Value> = message
        .envelope
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|a| {
            let path = a["path"].as_str().unwrap_or("");
            let mut out = a.clone();
            if let Ok(file) = super::attachment_file(message.id(), path) {
                out["file"] = json!(file.display().to_string());
            }
            out
        })
        .collect();
    let mut text = format!(
        "#{} {} {} · thread {} · {} → {} · {}\n{}{}",
        message.seq,
        message.kind(),
        message.priority(),
        message.thread(),
        message.from(),
        message.to(),
        message.text("created_at").unwrap_or(""),
        message.id(),
        if message
            .envelope
            .get("requires_approval")
            .and_then(Value::as_bool)
            == Some(true)
        {
            " · requires approval"
        } else {
            ""
        }
    );
    if let Some(parent) = message.text("in_reply_to") {
        text.push_str(&format!("\nin reply to {parent}"));
    }
    text.push('\n');
    text.push_str(&serde_json::to_string_pretty(&message.envelope["payload"]).unwrap_or_default());
    for f in &files {
        text.push_str(&format!(
            "\nattachment: {}",
            f["file"].as_str().or(f["path"].as_str()).unwrap_or("")
        ));
    }
    text.push_str(&format!(
        "\n{} for {agent}; read by {}.",
        if new {
            "Receipt written"
        } else {
            "Already read"
        },
        read_by.join(", ")
    ));
    Ok(json!({
        "agent": agent,
        "seq": message.seq,
        "origin": message.origin,
        "message": message.envelope,
        "attachments": files,
        "receipt": { "new": new },
        "readBy": read_by,
        "text": text,
    }))
}

async fn ack(pool: &SqlitePool, args: &Value, who: &Identity) -> Result<Value, String> {
    let agent = who.agent(pool).await?;
    let note = arg(args, "note");
    let mut keys: Vec<String> = args
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .collect();
    if args.get("all").and_then(Value::as_bool) == Some(true) {
        keys.extend(
            store::unread(pool, &agent, None)
                .await?
                .iter()
                .map(|m| m.id().to_string()),
        );
    }
    if keys.is_empty() {
        return Err("ack needs message ids (or all)".into());
    }
    let mut acknowledged = Vec::new();
    let mut already = Vec::new();
    for key in keys {
        let m = find(pool, &key).await?;
        if store::insert_receipt(pool, m.id(), &agent, None, note, Origin::Local).await? {
            acknowledged.push(m.id().to_string());
        } else {
            already.push(m.id().to_string());
        }
    }
    Ok(json!({
        "agent": agent,
        "acknowledged": acknowledged,
        "alreadyRead": already,
        "text": format!(
            "{} receipt(s) written for {agent}, {} already read.",
            acknowledged.len(),
            already.len()
        ),
    }))
}

async fn thread(pool: &SqlitePool, args: &Value) -> Result<Value, String> {
    let id = arg(args, "thread").ok_or("thread needs a thread id (a task id such as T-002)")?;
    let messages = store::list(
        pool,
        &store::Query {
            since: None,
            thread: Some(id.to_string()),
            limit: None,
        },
    )
    .await?;
    if messages.is_empty() {
        return Err(format!("no thread {id}"));
    }
    let mut rows = Vec::new();
    let mut text = format!("Thread {id}: {} message(s)", messages.len());
    for m in &messages {
        let read_by = readers(pool, m.id()).await?;
        text.push_str(&format!(
            "\n  #{:<4} {}  {:<15} {:>8} → {:<8} {}{}",
            m.seq,
            m.text("created_at").unwrap_or("").get(..16).unwrap_or(""),
            m.kind(),
            m.from(),
            m.to(),
            title_of(m),
            if read_by.is_empty() {
                String::new()
            } else {
                format!("  [read: {}]", read_by.join(", "))
            }
        ));
        let mut row = summary(m);
        row["readBy"] = json!(read_by);
        rows.push(row);
    }
    Ok(json!({ "threadId": id, "messages": rows, "text": text }))
}

async fn all_messages(pool: &SqlitePool) -> Result<Vec<Stored>, String> {
    store::list(pool, &store::Query::default()).await
}

/// Every task's current state, from its messages in store order.
pub async fn task_states(pool: &SqlitePool) -> Result<Vec<Value>, String> {
    let messages = all_messages(pool).await?;
    let mut tasks: BTreeMap<String, Value> = BTreeMap::new();
    // request message id → task id, for approvals that name only the message.
    let mut request_of: HashMap<String, String> = HashMap::new();
    for m in &messages {
        let task_id = m
            .payload("task_id")
            .map(str::to_string)
            .or_else(|| {
                m.kind()
                    .starts_with("approval.")
                    .then(|| m.payload("message_id"))
                    .flatten()
                    .and_then(|id| request_of.get(id).cloned())
            })
            .or_else(|| {
                (m.kind().starts_with("task.") && validate::is_task_id(m.thread()))
                    .then(|| m.thread().to_string())
            });
        let Some(task_id) = task_id else {
            continue;
        };
        let task = tasks.entry(task_id.clone()).or_insert_with(|| {
            json!({
                "taskId": task_id,
                "title": "",
                "requester": null,
                "assignee": null,
                "state": "unknown",
                "approval": "not needed",
                "threadId": m.thread(),
            })
        });
        let state = match m.kind() {
            "task.request" => {
                request_of.insert(m.id().to_string(), task_id.clone());
                task["title"] = json!(clip(m.payload("title").unwrap_or(""), 70));
                task["requester"] = json!(m.from());
                task["assignee"] = json!(m.to());
                task["autonomy"] = json!(m.payload("autonomy"));
                task["requestId"] = json!(m.id());
                let needs = m.envelope.get("requires_approval").and_then(Value::as_bool)
                    == Some(true)
                    || m.payload("autonomy") == Some("act_with_approval");
                task["approval"] = json!(if needs { "needed" } else { "not needed" });
                Some("requested".to_string())
            }
            "task.accept" => Some("accepted".into()),
            "task.progress" => Some("in-progress".into()),
            "task.result" => Some(m.payload("status").unwrap_or("done").to_string()),
            "task.fail" => Some("failed".into()),
            "task.decline" => Some("declined".into()),
            "task.cancel" => Some("cancelled".into()),
            "task.move" => m.payload("state").map(str::to_string),
            "approval.grant" | "approval.deny" => {
                let verdict = if m.kind() == "approval.grant" {
                    "granted"
                } else {
                    "denied"
                };
                // Only an approval AX Admin wrote on this machine counts; one
                // read from a folder or pulled from a remote is history.
                let counts = store::counts_as_user(m);
                if counts || task["approvalCounts"] != json!(true) {
                    task["approval"] = json!(if counts {
                        verdict.to_string()
                    } else {
                        format!("{verdict} ({})", m.origin)
                    });
                    task["approvalCounts"] = json!(counts);
                    task["approvalBy"] = json!(m.payload("decided_by"));
                    task["approvalAt"] = json!(m.text("created_at"));
                    task["approvalOrigin"] = json!(m.origin);
                }
                None
            }
            _ => None,
        };
        if let Some(state) = state {
            task["state"] = json!(state);
        }
        task["lastSeq"] = json!(m.seq);
        task["updatedAt"] = json!(m.text("created_at"));
    }
    Ok(tasks.into_values().collect())
}

async fn tasks(pool: &SqlitePool) -> Result<Value, String> {
    let tasks = task_states(pool).await?;
    let mut text = format!(
        "{} task(s)\n  task   state        approval          from → to             title",
        tasks.len()
    );
    for t in &tasks {
        let s = |k: &str| t[k].as_str().unwrap_or("-").to_string();
        text.push_str(&format!(
            "\n  {:<6} {:<12} {:<17} {:<21} {}",
            s("taskId"),
            s("state"),
            s("approval"),
            format!("{} → {}", s("requester"), s("assignee")),
            s("title")
        ));
    }
    Ok(json!({ "tasks": tasks, "text": text }))
}

/// Every finding's state: reported by `finding.report`, then the newest
/// `finding.status`.
pub async fn finding_states(pool: &SqlitePool) -> Result<Vec<Value>, String> {
    let mut findings: BTreeMap<String, Value> = BTreeMap::new();
    for m in all_messages(pool).await? {
        if !m.kind().starts_with("finding.") {
            continue;
        }
        let Some(id) = m.payload("finding_id").map(str::to_string) else {
            continue;
        };
        let f = findings.entry(id.clone()).or_insert_with(
            || json!({ "findingId": id, "title": "", "severity": null, "state": "reported" }),
        );
        if m.kind() == "finding.report" {
            f["title"] = json!(clip(m.payload("title").unwrap_or(""), 70));
            f["severity"] = json!(m.payload("severity"));
            f["reportedBy"] = json!(m.from());
        } else {
            f["state"] = json!(m.payload("state"));
            for (key, field) in [
                ("version", "version"),
                ("pullRequest", "pull_request"),
                ("reason", "reason"),
            ] {
                f[key] = json!(m.payload(field));
            }
            f["statusBy"] = json!(m.from());
        }
        f["lastSeq"] = json!(m.seq);
        f["updatedAt"] = json!(m.text("created_at"));
    }
    Ok(findings.into_values().collect())
}

async fn findings(pool: &SqlitePool) -> Result<Value, String> {
    let findings = finding_states(pool).await?;
    let mut text = format!(
        "{} finding(s)\n  id      state      severity  version       title",
        findings.len()
    );
    for f in &findings {
        let s = |k: &str| f[k].as_str().unwrap_or("-").to_string();
        text.push_str(&format!(
            "\n  {:<7} {:<10} {:<9} {:<13} {}",
            s("findingId"),
            s("state"),
            s("severity"),
            s("version"),
            s("title")
        ));
    }
    Ok(json!({ "findings": findings, "text": text }))
}

/// Most message lines and characters of the preflight inbox block.
pub const INBOX_LINES: usize = 5;
pub const INBOX_CHARS: usize = 600;

/// The `<ax_inbox>` block for `agent`: one line per unread message (P1
/// first, at most [`INBOX_LINES`]), then "ax bridge inbox for all"; at most
/// [`INBOX_CHARS`] characters. `None` when nothing is unread.
pub async fn inbox_block(pool: &SqlitePool, agent: &str) -> Option<String> {
    let total = store::unread_count(pool, agent).await.ok()?;
    if total == 0 {
        return None;
    }
    let messages = store::unread(pool, agent, Some(INBOX_LINES as i64))
        .await
        .ok()?;
    let head = format!("<ax_inbox agent=\"{agent}\" unread=\"{total}\">");
    let tail = "ax bridge inbox for all\n</ax_inbox>";
    let mut lines: Vec<String> = messages
        .iter()
        .map(|m| {
            clip(
                &format!(
                    "{} {} {} from {}: {}",
                    m.priority(),
                    m.kind(),
                    m.thread(),
                    m.from(),
                    title_of(m)
                ),
                110,
            )
        })
        .collect();
    let size = |lines: &[String]| {
        head.chars().count()
            + 1
            + lines.iter().map(|l| l.chars().count() + 1).sum::<usize>()
            + tail.chars().count()
    };
    while !lines.is_empty() && size(&lines) > INBOX_CHARS {
        lines.pop();
    }
    let mut out = head;
    out.push('\n');
    for line in lines {
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str(tail);
    Some(out)
}

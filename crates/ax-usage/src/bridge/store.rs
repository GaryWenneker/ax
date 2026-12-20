//! The bridge store in `usage.db`: messages and receipts, append-only.
//!
//! [`insert_message`] is the one write path for messages. It validates the
//! envelope, refuses user-only types for an agent writer, checks the links to
//! other messages and the attachment files, and assigns `seq` (store order) in
//! the same INSERT. Triggers refuse UPDATE and DELETE on both tables, so a
//! message or receipt, once written, never changes.

use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

use super::validate::{self, Sequence, USER_ONLY_TYPES};

/// Additive DDL, one statement per item (trigger bodies hold semicolons).
pub(crate) const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS ax_bridge_message (
  message_id TEXT PRIMARY KEY,
  seq INTEGER NOT NULL UNIQUE,
  thread_id TEXT NOT NULL,
  in_reply_to TEXT,
  created_at TEXT NOT NULL,
  from_agent TEXT NOT NULL,
  from_host TEXT,
  to_agent TEXT NOT NULL,
  type TEXT NOT NULL,
  priority TEXT NOT NULL DEFAULT 'P2',
  requires_approval INTEGER NOT NULL DEFAULT 0,
  project_root TEXT,
  \"references\" TEXT,
  payload TEXT NOT NULL,
  attachments TEXT,
  origin TEXT NOT NULL CHECK (origin IN ('local', 'import', 'remote')),
  envelope TEXT NOT NULL,
  stored_at_ms INTEGER NOT NULL
)",
    "CREATE INDEX IF NOT EXISTS idx_ax_bridge_message_thread ON ax_bridge_message(thread_id, seq)",
    "CREATE INDEX IF NOT EXISTS idx_ax_bridge_message_to ON ax_bridge_message(to_agent, seq)",
    "CREATE TABLE IF NOT EXISTS ax_bridge_receipt (
  message_id TEXT NOT NULL,
  agent TEXT NOT NULL,
  read_at TEXT NOT NULL,
  note TEXT,
  origin TEXT NOT NULL DEFAULT 'local',
  PRIMARY KEY (message_id, agent)
)",
    "CREATE TABLE IF NOT EXISTS ax_bridge_agent (
  id TEXT PRIMARY KEY,
  ax_agent TEXT,
  record TEXT NOT NULL,
  updated_at_ms INTEGER NOT NULL
)",
    // The ax sessions that wrote in a thread, per agent: History links to them.
    "CREATE TABLE IF NOT EXISTS ax_bridge_session (
  thread_id TEXT NOT NULL,
  agent TEXT NOT NULL,
  session_id TEXT NOT NULL,
  project_root TEXT,
  first_seq INTEGER NOT NULL,
  PRIMARY KEY (thread_id, agent, session_id)
)",
    // A bridge task and the durable task that follows it in the assignee's session.
    "CREATE TABLE IF NOT EXISTS ax_bridge_task_link (
  task_id TEXT NOT NULL,
  agent TEXT NOT NULL,
  session_id TEXT NOT NULL,
  project_root TEXT NOT NULL,
  durable_task TEXT NOT NULL,
  state TEXT NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (task_id, agent)
)",
    // How far push and pull got, per remote server (message seq and receipt rowid).
    "CREATE TABLE IF NOT EXISTS ax_bridge_remote_cursor (
  remote TEXT PRIMARY KEY,
  pushed_seq INTEGER NOT NULL DEFAULT 0,
  pushed_receipt INTEGER NOT NULL DEFAULT 0,
  pulled_seq INTEGER NOT NULL DEFAULT 0,
  pulled_receipt INTEGER NOT NULL DEFAULT 0,
  updated_at_ms INTEGER NOT NULL
)",
    "CREATE TRIGGER IF NOT EXISTS ax_bridge_message_append_only_u BEFORE UPDATE ON ax_bridge_message BEGIN SELECT RAISE(ABORT, 'ax_bridge_message is append-only'); END",
    "CREATE TRIGGER IF NOT EXISTS ax_bridge_message_append_only_d BEFORE DELETE ON ax_bridge_message BEGIN SELECT RAISE(ABORT, 'ax_bridge_message is append-only'); END",
    "CREATE TRIGGER IF NOT EXISTS ax_bridge_receipt_append_only_u BEFORE UPDATE ON ax_bridge_receipt BEGIN SELECT RAISE(ABORT, 'ax_bridge_receipt is append-only'); END",
    "CREATE TRIGGER IF NOT EXISTS ax_bridge_receipt_append_only_d BEFORE DELETE ON ax_bridge_receipt BEGIN SELECT RAISE(ABORT, 'ax_bridge_receipt is append-only'); END",
];

/// Where a message came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// Written on this machine.
    Local,
    /// Read from a v1 folder or an export.
    Import,
    /// Pulled from the user's ax remote server.
    Remote,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Local => "local",
            Origin::Import => "import",
            Origin::Remote => "remote",
        }
    }
}

/// Who asks for the write; decides which types may be written and where the
/// row may say it came from.
///
/// | writer | origins | user-only types |
/// |---|---|---|
/// | `Agent` | local, import | refused |
/// | `Admin` | local | written |
/// | `Transfer` | import, remote | kept as history, never local |
///
/// So an approval with `origin = local` can only have been written by
/// `Writer::Admin`: that is the one approval that counts as the user's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writer {
    /// An agent through `ax bridge` or `ax_bridge`: never a user-only type.
    Agent,
    /// AX Admin, after the user signed in: the only writer of approvals and
    /// task moves on this machine.
    Admin,
    /// An import or a pull: history as it was written elsewhere.
    Transfer,
}

impl Writer {
    /// Whether this writer may store a row with `origin`.
    pub fn allows(self, origin: Origin) -> bool {
        matches!(
            (self, origin),
            (Writer::Agent, Origin::Local | Origin::Import)
                | (Writer::Admin, Origin::Local)
                | (Writer::Transfer, Origin::Import | Origin::Remote)
        )
    }
}

fn origin_refusal(writer: Writer, origin: Origin) -> String {
    format!(
        "a {} write cannot be stored with origin {}",
        match writer {
            Writer::Agent => "agent",
            Writer::Admin => "AX Admin",
            Writer::Transfer => "transfer",
        },
        origin.as_str()
    )
}

/// Whether a stored approval or task move is the user's own word: written on
/// this machine, which only `Writer::Admin` can do (see [`Writer`]).
pub fn counts_as_user(m: &Stored) -> bool {
    m.origin == Origin::Local.as_str() && USER_ONLY_TYPES.contains(&m.kind())
}

/// The refusal for a user-only type written by an agent.
pub fn refusal(kind: &str) -> String {
    format!("{kind} is refused: only AX Admin writes approvals (approval.grant, approval.deny, task.move)")
}

/// One stored message.
#[derive(Clone, Debug)]
pub struct Stored {
    pub seq: i64,
    pub origin: String,
    /// The v1 envelope without `sequence`.
    pub envelope: Value,
    pub stored_at_ms: i64,
}

impl Stored {
    pub fn id(&self) -> &str {
        self.text("message_id").unwrap_or("")
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.envelope.get(key).and_then(Value::as_str)
    }

    pub fn kind(&self) -> &str {
        self.text("type").unwrap_or("")
    }

    pub fn thread(&self) -> &str {
        self.text("thread_id").unwrap_or("")
    }

    pub fn from(&self) -> &str {
        self.envelope
            .pointer("/from/agent")
            .and_then(Value::as_str)
            .unwrap_or("")
    }

    pub fn to(&self) -> &str {
        self.envelope
            .pointer("/to/agent")
            .and_then(Value::as_str)
            .unwrap_or("")
    }

    pub fn priority(&self) -> &str {
        self.text("priority").unwrap_or("P2")
    }

    pub fn payload(&self, key: &str) -> Option<&str> {
        self.envelope
            .pointer(&format!("/payload/{key}"))
            .and_then(Value::as_str)
    }
}

/// One receipt: `agent` has read `message_id`.
#[derive(Clone, Debug, Serialize)]
pub struct Receipt {
    pub message_id: String,
    pub agent: String,
    pub read_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One registered participant (v1 `agents.json`).
#[derive(Clone, Debug)]
pub struct Agent {
    pub id: String,
    pub ax_agent: Option<String>,
    pub record: Value,
}

fn db(e: sqlx::Error) -> String {
    format!("bridge store: {e}")
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// A UTC time as the v1 files write it.
pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

const COLUMNS: &str = "seq, origin, envelope, stored_at_ms";

fn stored(row: &sqlx::sqlite::SqliteRow) -> Stored {
    let envelope: String = row.get("envelope");
    Stored {
        seq: row.get("seq"),
        origin: row.get("origin"),
        envelope: serde_json::from_str(&envelope).unwrap_or(Value::Null),
        stored_at_ms: row.get("stored_at_ms"),
    }
}

pub async fn exists(pool: &SqlitePool, message_id: &str) -> Result<bool, String> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ax_bridge_message WHERE message_id = ?1")
        .bind(message_id)
        .fetch_one(pool)
        .await
        .map_err(db)?;
    Ok(n > 0)
}

/// Appends one message. Returns the stored row with its `seq`.
///
/// `envelope` is a v1 envelope; a `sequence` in it is dropped (the store
/// orders messages itself). Attachment files must already be in the
/// attachment folder ([`super::store_attachment`]).
pub async fn insert_message(
    pool: &SqlitePool,
    mut envelope: Value,
    origin: Origin,
    writer: Writer,
) -> Result<Stored, String> {
    let kind = envelope
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if !writer.allows(origin) {
        return Err(origin_refusal(writer, origin));
    }
    if writer == Writer::Agent && USER_ONLY_TYPES.contains(&kind.as_str()) {
        return Err(refusal(&kind));
    }
    if let Some(obj) = envelope.as_object_mut() {
        obj.remove("sequence");
    }
    let errors = validate::check_message(&envelope, Sequence::Optional, None);
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    let message_id = envelope["message_id"].as_str().unwrap_or("").to_string();
    if exists(pool, &message_id).await? {
        return Err(format!("message {message_id} already exists"));
    }
    if let Some(parent) = envelope.get("in_reply_to").and_then(Value::as_str) {
        if !exists(pool, parent).await? {
            return Err(format!("in_reply_to {parent} does not exist"));
        }
    }
    if kind.starts_with("approval.") {
        if let Some(target) = envelope
            .pointer("/payload/message_id")
            .and_then(Value::as_str)
        {
            if !exists(pool, target).await? {
                return Err(format!("approval for unknown message {target}"));
            }
        }
    }
    for att in envelope
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        super::check_stored_attachment(&message_id, att)?;
    }

    let text = |v: Option<&Value>| v.map(|v| v.to_string());
    let row = sqlx::query(
        "INSERT INTO ax_bridge_message (
           message_id, seq, thread_id, in_reply_to, created_at, from_agent, from_host,
           to_agent, type, priority, requires_approval, project_root, \"references\",
           payload, attachments, origin, envelope, stored_at_ms)
         VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM ax_bridge_message), ?2, ?3, ?4,
           ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
         RETURNING seq",
    )
    .bind(&message_id)
    .bind(envelope["thread_id"].as_str())
    .bind(envelope.get("in_reply_to").and_then(Value::as_str))
    .bind(envelope["created_at"].as_str())
    .bind(envelope.pointer("/from/agent").and_then(Value::as_str))
    .bind(envelope.pointer("/from/host").and_then(Value::as_str))
    .bind(envelope.pointer("/to/agent").and_then(Value::as_str))
    .bind(&kind)
    .bind(
        envelope
            .get("priority")
            .and_then(Value::as_str)
            .unwrap_or("P2"),
    )
    .bind(envelope.get("requires_approval").and_then(Value::as_bool) == Some(true))
    .bind(envelope.pointer("/project/root").and_then(Value::as_str))
    .bind(text(envelope.get("references")))
    .bind(envelope["payload"].to_string())
    .bind(text(envelope.get("attachments")))
    .bind(origin.as_str())
    .bind(envelope.to_string())
    .bind(now_ms())
    .fetch_one(pool)
    .await
    .map_err(db)?;
    let seq: i64 = row.get("seq");
    Ok(Stored {
        seq,
        origin: origin.as_str().into(),
        envelope,
        stored_at_ms: now_ms(),
    })
}

/// Writes that `agent` has read `message_id`. Returns false when that
/// receipt already existed (the first one stays).
pub async fn insert_receipt(
    pool: &SqlitePool,
    message_id: &str,
    agent: &str,
    read_at: Option<&str>,
    note: Option<&str>,
    origin: Origin,
) -> Result<bool, String> {
    if !validate::is_agent_id(agent) {
        return Err(format!(
            "agent \"{agent}\" does not match ^[a-z][a-z0-9-]*$"
        ));
    }
    if let Some(t) = read_at.filter(|t| !validate::is_date_time(t)) {
        return Err(format!("read_at {t} is not a date-time"));
    }
    if !exists(pool, message_id).await? {
        return Err(format!("message {message_id} does not exist"));
    }
    let done = sqlx::query(
        "INSERT OR IGNORE INTO ax_bridge_receipt (message_id, agent, read_at, note, origin)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(message_id)
    .bind(agent)
    .bind(read_at.map_or_else(now_rfc3339, str::to_string))
    .bind(note)
    .bind(origin.as_str())
    .execute(pool)
    .await
    .map_err(db)?;
    Ok(done.rows_affected() == 1)
}

pub async fn get(pool: &SqlitePool, message_id: &str) -> Result<Option<Stored>, String> {
    let sql = format!("SELECT {COLUMNS} FROM ax_bridge_message WHERE message_id = ?1");
    Ok(sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(message_id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .as_ref()
        .map(stored))
}

/// Which messages [`list`] returns, in store order.
#[derive(Clone, Debug, Default)]
pub struct Query {
    /// Only messages with a `seq` above this.
    pub since: Option<i64>,
    pub thread: Option<String>,
    pub limit: Option<i64>,
}

pub async fn list(pool: &SqlitePool, q: &Query) -> Result<Vec<Stored>, String> {
    let sql = format!(
        "SELECT {COLUMNS} FROM ax_bridge_message
         WHERE seq > ?1 AND (?2 IS NULL OR thread_id = ?2)
         ORDER BY seq LIMIT ?3"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(q.since.unwrap_or(0))
        .bind(q.thread.as_deref())
        .bind(q.limit.unwrap_or(-1))
        .fetch_all(pool)
        .await
        .map_err(db)?;
    Ok(rows.iter().map(stored).collect())
}

const UNREAD_WHERE: &str = "(m.to_agent = ?1 OR (m.to_agent = 'any' AND m.from_agent <> ?1))
  AND NOT EXISTS (SELECT 1 FROM ax_bridge_receipt r
                  WHERE r.message_id = m.message_id AND r.agent = ?1)";

/// Messages for `agent` (addressed to it or to `any`) it has no receipt
/// for: P1 first, then oldest first.
pub async fn unread(
    pool: &SqlitePool,
    agent: &str,
    limit: Option<i64>,
) -> Result<Vec<Stored>, String> {
    let sql = format!(
        "SELECT {COLUMNS} FROM ax_bridge_message m WHERE {UNREAD_WHERE}
         ORDER BY CASE m.priority WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END, m.seq
         LIMIT ?2"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(agent)
        .bind(limit.unwrap_or(-1))
        .fetch_all(pool)
        .await
        .map_err(db)?;
    Ok(rows.iter().map(stored).collect())
}

pub async fn unread_count(pool: &SqlitePool, agent: &str) -> Result<i64, String> {
    let sql = format!("SELECT COUNT(*) FROM ax_bridge_message m WHERE {UNREAD_WHERE}");
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(agent)
        .fetch_one(pool)
        .await
        .map_err(db)
}

/// Every receipt, or those of one message.
pub async fn receipts(pool: &SqlitePool, message_id: Option<&str>) -> Result<Vec<Receipt>, String> {
    let rows = sqlx::query(
        "SELECT message_id, agent, read_at, note FROM ax_bridge_receipt
         WHERE ?1 IS NULL OR message_id = ?1 ORDER BY read_at, message_id, agent",
    )
    .bind(message_id)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    Ok(rows
        .iter()
        .map(|r| Receipt {
            message_id: r.get("message_id"),
            agent: r.get("agent"),
            read_at: r.get("read_at"),
            note: r.get("note"),
        })
        .collect())
}

/// Adds or replaces a participant record (`id` required; `ax_agent` is the
/// name ax sees for it).
pub async fn upsert_agent(pool: &SqlitePool, record: &Value) -> Result<String, String> {
    let id = record
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| validate::is_agent_id(id))
        .ok_or_else(|| "an agent record needs an id matching ^[a-z][a-z0-9-]*$".to_string())?;
    let ax_agent = record
        .get("ax_agent")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    sqlx::query(
        "INSERT INTO ax_bridge_agent (id, ax_agent, record, updated_at_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET ax_agent = excluded.ax_agent, record = excluded.record,
           updated_at_ms = excluded.updated_at_ms",
    )
    .bind(id)
    .bind(ax_agent)
    .bind(record.to_string())
    .bind(now_ms())
    .execute(pool)
    .await
    .map_err(db)?;
    Ok(id.to_string())
}

pub async fn agents(pool: &SqlitePool) -> Result<Vec<Agent>, String> {
    let rows = sqlx::query("SELECT id, ax_agent, record FROM ax_bridge_agent ORDER BY id")
        .fetch_all(pool)
        .await
        .map_err(db)?;
    Ok(rows
        .iter()
        .map(|r| {
            let record: String = r.get("record");
            Agent {
                id: r.get("id"),
                ax_agent: r.get("ax_agent"),
                record: serde_json::from_str(&record).unwrap_or_else(|_| json!({})),
            }
        })
        .collect())
}

/// The highest `seq` in the store (0 when empty).
pub async fn last_seq(pool: &SqlitePool) -> Result<i64, String> {
    sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) FROM ax_bridge_message")
        .fetch_one(pool)
        .await
        .map_err(db)
}

/// One receipt with its store position (`rowid`), for push and pull.
#[derive(Clone, Debug, Serialize)]
pub struct NumberedReceipt {
    pub pos: i64,
    #[serde(flatten)]
    pub receipt: Receipt,
}

/// Receipts after store position `after`, oldest first.
pub async fn receipts_after(
    pool: &SqlitePool,
    after: i64,
    limit: i64,
) -> Result<Vec<NumberedReceipt>, String> {
    let rows = sqlx::query(
        "SELECT rowid AS pos, message_id, agent, read_at, note FROM ax_bridge_receipt
         WHERE rowid > ?1 ORDER BY rowid LIMIT ?2",
    )
    .bind(after)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    Ok(rows
        .iter()
        .map(|r| NumberedReceipt {
            pos: r.get("pos"),
            receipt: Receipt {
                message_id: r.get("message_id"),
                agent: r.get("agent"),
                read_at: r.get("read_at"),
                note: r.get("note"),
            },
        })
        .collect())
}

/// The highest receipt position (0 when there is none).
pub async fn last_receipt_pos(pool: &SqlitePool) -> Result<i64, String> {
    sqlx::query_scalar("SELECT COALESCE(MAX(rowid), 0) FROM ax_bridge_receipt")
        .fetch_one(pool)
        .await
        .map_err(db)
}

/// Records that `agent` wrote in `thread` from ax session `session`.
pub async fn record_session(
    pool: &SqlitePool,
    thread: &str,
    agent: &str,
    session: &str,
    project_root: Option<&str>,
    seq: i64,
) -> Result<(), String> {
    sqlx::query(
        "INSERT OR IGNORE INTO ax_bridge_session (thread_id, agent, session_id, project_root, first_seq)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(thread)
    .bind(agent)
    .bind(session)
    .bind(project_root)
    .bind(seq)
    .execute(pool)
    .await
    .map_err(db)?;
    Ok(())
}

/// One ax session that wrote in a thread.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSession {
    pub thread_id: String,
    pub agent: String,
    pub session_id: String,
    pub project_root: Option<String>,
    pub first_seq: i64,
}

/// The sessions of one thread, or of every thread.
pub async fn thread_sessions(
    pool: &SqlitePool,
    thread: Option<&str>,
) -> Result<Vec<ThreadSession>, String> {
    let rows = sqlx::query(
        "SELECT thread_id, agent, session_id, project_root, first_seq FROM ax_bridge_session
         WHERE ?1 IS NULL OR thread_id = ?1 ORDER BY thread_id, first_seq",
    )
    .bind(thread)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    Ok(rows
        .iter()
        .map(|r| ThreadSession {
            thread_id: r.get("thread_id"),
            agent: r.get("agent"),
            session_id: r.get("session_id"),
            project_root: r.get("project_root"),
            first_seq: r.get("first_seq"),
        })
        .collect())
}

/// The durable task that follows a bridge task in its assignee's session.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskLink {
    pub task_id: String,
    pub agent: String,
    pub session_id: String,
    pub project_root: String,
    pub durable_task: String,
    pub state: String,
}

pub async fn task_link(
    pool: &SqlitePool,
    task_id: &str,
    agent: &str,
) -> Result<Option<TaskLink>, String> {
    let row = sqlx::query(
        "SELECT task_id, agent, session_id, project_root, durable_task, state
         FROM ax_bridge_task_link WHERE task_id = ?1 AND agent = ?2",
    )
    .bind(task_id)
    .bind(agent)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    Ok(row.map(|r| TaskLink {
        task_id: r.get("task_id"),
        agent: r.get("agent"),
        session_id: r.get("session_id"),
        project_root: r.get("project_root"),
        durable_task: r.get("durable_task"),
        state: r.get("state"),
    }))
}

pub async fn task_links(pool: &SqlitePool) -> Result<Vec<TaskLink>, String> {
    let rows = sqlx::query(
        "SELECT task_id, agent, session_id, project_root, durable_task, state
         FROM ax_bridge_task_link ORDER BY task_id, agent",
    )
    .fetch_all(pool)
    .await
    .map_err(db)?;
    Ok(rows
        .iter()
        .map(|r| TaskLink {
            task_id: r.get("task_id"),
            agent: r.get("agent"),
            session_id: r.get("session_id"),
            project_root: r.get("project_root"),
            durable_task: r.get("durable_task"),
            state: r.get("state"),
        })
        .collect())
}

pub async fn save_task_link(pool: &SqlitePool, link: &TaskLink) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO ax_bridge_task_link
           (task_id, agent, session_id, project_root, durable_task, state, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(task_id, agent) DO UPDATE SET session_id = excluded.session_id,
           project_root = excluded.project_root, durable_task = excluded.durable_task,
           state = excluded.state, updated_at_ms = excluded.updated_at_ms",
    )
    .bind(&link.task_id)
    .bind(&link.agent)
    .bind(&link.session_id)
    .bind(&link.project_root)
    .bind(&link.durable_task)
    .bind(&link.state)
    .bind(now_ms())
    .execute(pool)
    .await
    .map_err(db)?;
    Ok(())
}

/// How far push and pull got with one remote server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cursor {
    pub pushed_seq: i64,
    pub pushed_receipt: i64,
    pub pulled_seq: i64,
    pub pulled_receipt: i64,
}

pub async fn cursor(pool: &SqlitePool, remote: &str) -> Result<Cursor, String> {
    let row = sqlx::query(
        "SELECT pushed_seq, pushed_receipt, pulled_seq, pulled_receipt
         FROM ax_bridge_remote_cursor WHERE remote = ?1",
    )
    .bind(remote)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    Ok(row
        .map(|r| Cursor {
            pushed_seq: r.get("pushed_seq"),
            pushed_receipt: r.get("pushed_receipt"),
            pulled_seq: r.get("pulled_seq"),
            pulled_receipt: r.get("pulled_receipt"),
        })
        .unwrap_or_default())
}

pub async fn save_cursor(pool: &SqlitePool, remote: &str, c: &Cursor) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO ax_bridge_remote_cursor
           (remote, pushed_seq, pushed_receipt, pulled_seq, pulled_receipt, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(remote) DO UPDATE SET pushed_seq = excluded.pushed_seq,
           pushed_receipt = excluded.pushed_receipt, pulled_seq = excluded.pulled_seq,
           pulled_receipt = excluded.pulled_receipt, updated_at_ms = excluded.updated_at_ms",
    )
    .bind(remote)
    .bind(c.pushed_seq)
    .bind(c.pushed_receipt)
    .bind(c.pulled_seq)
    .bind(c.pulled_receipt)
    .bind(now_ms())
    .execute(pool)
    .await
    .map_err(db)?;
    Ok(())
}

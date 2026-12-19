//! `ax bridge push|pull`: bridge messages and receipts between this machine
//! and the user's ax remote server (spec ax-bridge-v2, section 2.5).
//!
//! The remote server answers one remote-only MCP tool, `ax_bridge_remote`,
//! with four actions ([`serve`]):
//!
//! - `push` stores messages and receipts sent to it;
//! - `pull` returns the messages and receipts after a cursor;
//! - `put_file` and `get_file` move attachment bytes in chunks, because a
//!   remote MCP request body is small.
//!
//! Only bridge messages, their attachments and receipts travel. Messages are
//! idempotent by `message_id`, receipts by `(message_id, agent)`. Whatever
//! arrives from elsewhere is stored with `Origin::Remote` and
//! `Writer::Transfer`, so an approval that travels is shown, never counted as
//! the user's word on the machine that receives it. Push and pull keep a
//! cursor per remote server (`ax_bridge_remote_cursor`) and send only what is
//! new.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

use base64::Engine as _;
use serde_json::{json, Value};
use sqlx::SqlitePool;

use super::store::{self, Cursor, Origin, Stored, Writer};

/// The remote-only MCP tool on the ax remote server.
pub const TOOL: &str = "ax_bridge_remote";
/// Actions of [`TOOL`] that change the server's store.
pub const WRITE_ACTIONS: &[&str] = &["push", "put_file"];
/// Raw bytes per attachment chunk: about 87 KB as base64, under the remote
/// server's 128 KB request limit.
pub const CHUNK: usize = 64 * 1024;
/// Most bytes of message JSON in one push request.
const PUSH_BYTES: usize = 96 * 1024;
/// Most messages and receipts one pull answer holds.
const PULL_MESSAGES: i64 = 100;
const PULL_RECEIPTS: i64 = 500;
/// Most bytes of message JSON one pull answer holds.
const PULL_BYTES: usize = 4 * 1024 * 1024;

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

// ---------------------------------------------------------------- server side

/// Runs one action of [`TOOL`] against this machine's bridge store. The
/// remote server decides who may call which action before it calls this.
pub async fn serve(pool: &SqlitePool, action: &str, args: &Value) -> Result<Value, String> {
    match action {
        "push" => accept_push(pool, args).await,
        "pull" => answer_pull(pool, args).await,
        "put_file" => put_file(pool, args).await,
        "get_file" => get_file(pool, args).await,
        other => Err(format!(
            "unknown action {other}; one of push, pull, put_file, get_file"
        )),
    }
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} is missing"))
}

/// Stores the messages and receipts of one push. Every message is checked as
/// if it were written here; attachments must have been sent with `put_file`.
async fn accept_push(pool: &SqlitePool, args: &Value) -> Result<Value, String> {
    let (stored, known, rejected) =
        store_messages(pool, args.get("messages"), Origin::Remote).await;
    let (receipts_stored, receipts_known, receipts_rejected) =
        store_receipts(pool, args.get("receipts"), Origin::Remote).await;
    Ok(json!({
        "messages": { "stored": stored, "known": known, "rejected": rejected },
        "receipts": { "stored": receipts_stored, "known": receipts_known, "rejected": receipts_rejected },
    }))
}

/// Stores transferred envelopes in order. Returns (stored, known, rejected).
async fn store_messages(
    pool: &SqlitePool,
    messages: Option<&Value>,
    origin: Origin,
) -> (usize, usize, Vec<Value>) {
    let (mut stored, mut known, mut rejected) = (0, 0, Vec::new());
    for envelope in messages.and_then(Value::as_array).into_iter().flatten() {
        let id = envelope["message_id"].as_str().unwrap_or("").to_string();
        match store::exists(pool, &id).await {
            Ok(true) => {
                known += 1;
                continue;
            }
            Ok(false) => {}
            Err(e) => {
                rejected.push(json!({ "messageId": id, "error": e }));
                continue;
            }
        }
        match store::insert_message(pool, envelope.clone(), origin, Writer::Transfer).await {
            Ok(_) => stored += 1,
            Err(e) => {
                super::drop_orphan_attachments(pool, &id).await;
                rejected.push(json!({ "messageId": id, "error": e }));
            }
        }
    }
    (stored, known, rejected)
}

async fn store_receipts(
    pool: &SqlitePool,
    receipts: Option<&Value>,
    origin: Origin,
) -> (usize, usize, Vec<Value>) {
    let (mut stored, mut known, mut rejected) = (0, 0, Vec::new());
    for r in receipts.and_then(Value::as_array).into_iter().flatten() {
        let mut check = json!({
            "protocol": "ax.bridge.receipt",
            "schema_version": 1,
            "message_id": r["message_id"],
            "agent": r["agent"],
            "read_at": r["read_at"],
        });
        if let Some(note) = r.get("note").filter(|n| !n.is_null()) {
            check["note"] = note.clone();
        }
        let errors = super::validate::check_receipt(&check);
        let (id, agent) = (
            r["message_id"].as_str().unwrap_or(""),
            r["agent"].as_str().unwrap_or(""),
        );
        if !errors.is_empty() {
            rejected.push(json!({ "messageId": id, "agent": agent, "error": errors.join("; ") }));
            continue;
        }
        match store::insert_receipt(
            pool,
            id,
            agent,
            r["read_at"].as_str(),
            r["note"].as_str(),
            origin,
        )
        .await
        {
            Ok(true) => stored += 1,
            Ok(false) => known += 1,
            Err(e) => rejected.push(json!({ "messageId": id, "agent": agent, "error": e })),
        }
    }
    (stored, known, rejected)
}

/// The messages and receipts after the caller's cursor, oldest first.
async fn answer_pull(pool: &SqlitePool, args: &Value) -> Result<Value, String> {
    let since_seq = args.get("sinceSeq").and_then(Value::as_i64).unwrap_or(0);
    let since_receipt = args
        .get("sinceReceipt")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let batch = store::list(
        pool,
        &store::Query {
            since: Some(since_seq),
            thread: None,
            limit: Some(PULL_MESSAGES),
        },
    )
    .await?;
    let mut messages = Vec::new();
    let mut bytes = 0;
    let mut last_seq = since_seq;
    for m in &batch {
        let size = m.envelope.to_string().len();
        if !messages.is_empty() && bytes + size > PULL_BYTES {
            break;
        }
        bytes += size;
        last_seq = m.seq;
        messages.push(json!({ "seq": m.seq, "envelope": m.envelope }));
    }
    let receipts = store::receipts_after(pool, since_receipt, PULL_RECEIPTS).await?;
    let last_receipt = receipts.last().map_or(since_receipt, |r| r.pos);
    let more = last_seq < store::last_seq(pool).await?
        || last_receipt < store::last_receipt_pos(pool).await?;
    Ok(json!({
        "messages": messages,
        "receipts": receipts,
        "lastSeq": last_seq,
        "lastReceipt": last_receipt,
        "more": more,
    }))
}

/// Where the parts of an incoming attachment wait until they are complete.
fn incoming_file(message_id: &str, path: &str) -> Result<PathBuf, String> {
    let name = super::attachment_name(message_id, path)?;
    Ok(super::bridge_dir()
        .join("incoming")
        .join(message_id)
        .join(format!("{name}.part")))
}

/// Receives one chunk of an attachment. Chunks arrive in order; the last one
/// is checked against the sha256 and moves the file into the store. A file
/// the store already holds with that sha256 is complete at once.
async fn put_file(_pool: &SqlitePool, args: &Value) -> Result<Value, String> {
    let message_id = text(args, "messageId")?;
    let path = text(args, "path")?;
    let sha = text(args, "sha256")?;
    let size = args
        .get("size")
        .and_then(Value::as_u64)
        .ok_or("size is missing")?;
    if size > super::MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "{path} is {size} bytes; an attachment is at most 20 MB"
        ));
    }
    if !super::validate::is_message_id(message_id) {
        return Err(format!("{message_id} is not a message id"));
    }
    let dest = super::attachment_file(message_id, path)?;
    if dest.exists() {
        if super::sha256_file(&dest)? == sha {
            return Ok(json!({ "complete": true, "received": size }));
        }
        return Err(format!(
            "attachment {path} already exists with other content; attached files never change"
        ));
    }
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
    let data = b64()
        .decode(text(args, "dataBase64").unwrap_or(""))
        .map_err(|e| format!("dataBase64: {e}"))?;
    if data.len() > CHUNK {
        return Err(format!("a chunk is at most {CHUNK} bytes"));
    }
    let part = incoming_file(message_id, path)?;
    let dir = part.parent().expect("incoming folder");
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if offset == 0 && have > 0 {
        // A new upload of the same file starts over.
        std::fs::remove_file(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    } else if offset != have {
        return Err(format!(
            "chunk at {offset} does not follow the {have} bytes received; send from {have}"
        ));
    }
    if offset + data.len() as u64 > size {
        return Err("the chunk goes past the file size".into());
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&part)
        .map_err(|e| format!("{}: {e}", part.display()))?;
    file.write_all(&data)
        .map_err(|e| format!("{}: {e}", part.display()))?;
    drop(file);
    let received = offset + data.len() as u64;
    if received < size {
        return Ok(json!({ "complete": false, "received": received }));
    }
    if super::sha256_file(&part)? != sha {
        let _ = std::fs::remove_file(&part);
        return Err(format!("attachment checksum differs: {path}"));
    }
    let target = dest.parent().expect("attachment folder");
    std::fs::create_dir_all(target).map_err(|e| format!("{}: {e}", target.display()))?;
    std::fs::rename(&part, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let _ = std::fs::remove_dir(dir);
    Ok(json!({ "complete": true, "received": received }))
}

/// Sends one chunk of an attachment of a stored message.
async fn get_file(pool: &SqlitePool, args: &Value) -> Result<Value, String> {
    let message_id = text(args, "messageId")?;
    let path = text(args, "path")?;
    let m = store::get(pool, message_id)
        .await?
        .ok_or_else(|| format!("no message {message_id}"))?;
    let listed = m
        .envelope
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|a| a["path"].as_str() == Some(path));
    if !listed {
        return Err(format!("{path} is not an attachment of {message_id}"));
    }
    let file = super::attachment_file(message_id, path)?;
    let size = std::fs::metadata(&file)
        .map_err(|e| format!("{path}: {e}"))?
        .len();
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
    if offset > size {
        return Err("offset past the end of the file".into());
    }
    let mut f = std::fs::File::open(&file).map_err(|e| format!("{path}: {e}"))?;
    f.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("{path}: {e}"))?;
    let mut buf = vec![0; CHUNK.min((size - offset) as usize)];
    f.read_exact(&mut buf).map_err(|e| format!("{path}: {e}"))?;
    Ok(json!({
        "size": size,
        "offset": offset,
        "dataBase64": b64().encode(&buf),
        "done": offset + buf.len() as u64 >= size,
    }))
}

// ---------------------------------------------------------------- client side

/// Calls [`TOOL`] on one remote server.
#[allow(async_fn_in_trait)]
pub trait Transport {
    /// Where the server is: the key of the push and pull cursor.
    fn label(&self) -> String;
    async fn call(&mut self, args: Value) -> Result<Value, String>;
}

/// The user's ax remote server: its MCP endpoint and a bearer credential (an
/// API key, or the access token of `ax mcp remote login`).
pub struct Target {
    pub url: String,
    pub token: String,
    /// How the target was chosen, for the answer: `--remote`, `AX_BRIDGE_REMOTE`, the sign-in.
    pub source: String,
}

/// A minimal MCP Streamable HTTP client for [`TOOL`]. JSON answers only.
pub struct McpClient {
    http: reqwest::Client,
    url: String,
    token: String,
    session: Option<String>,
    version: String,
    next_id: i64,
}

const PROTOCOL_VERSION: &str = "2025-06-18";

impl McpClient {
    pub async fn connect(target: &Target) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(130))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        let mut client = Self {
            http,
            url: target.url.clone(),
            token: target.token.clone(),
            session: None,
            version: PROTOCOL_VERSION.into(),
            next_id: 1,
        };
        let init = client
            .post(&json!({
                "jsonrpc": "2.0", "id": 0, "method": "initialize",
                "params": {
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "ax-bridge-transfer", "version": env!("CARGO_PKG_VERSION")}
                }
            }))
            .await?
            .ok_or("the remote did not answer initialize")?;
        match init
            .pointer("/result/protocolVersion")
            .and_then(Value::as_str)
        {
            Some(v) => client.version = v.to_string(),
            None => return Err(format!("remote initialize failed: {}", init["error"])),
        }
        client
            .post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await?;
        Ok(client)
    }

    async fn post(&mut self, body: &Value) -> Result<Option<Value>, String> {
        let mut request = self
            .http
            .post(&self.url)
            .bearer_auth(&self.token)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", &self.version)
            .body(body.to_string());
        if let Some(id) = &self.session {
            request = request.header("mcp-session-id", id);
        }
        let response = request
            .send()
            .await
            .map_err(|e| format!("the ax remote server at {} is unreachable: {e}", self.url))?;
        if let Some(id) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.session = Some(id.to_string());
        }
        let status = response.status();
        if status.as_u16() == 202 || status.as_u16() == 204 {
            return Ok(None);
        }
        if status.as_u16() == 401 {
            return Err(format!(
                "the ax remote server refused the credential ({status}); sign in again with ax mcp remote login {}",
                self.url
            ));
        }
        if status.as_u16() == 403 {
            return Err(format!(
                "the ax remote server refused the call ({status}): push needs a credential with write access, pull one with read access to the project"
            ));
        }
        if !status.is_success() {
            return Err(format!("the ax remote server answered {status}"));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| format!("the ax remote server is unreachable: {e}"))?;
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("the remote answer is too large".into());
        }
        let text = String::from_utf8_lossy(&bytes);
        // A server may answer as an event stream with one data line.
        let json_text = if text.trim_start().starts_with('{') {
            text.to_string()
        } else {
            text.lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .map(str::trim)
                .collect::<Vec<_>>()
                .join("")
        };
        serde_json::from_str(&json_text)
            .map(Some)
            .map_err(|_| "the remote answer is not JSON".to_string())
    }
}

impl Transport for McpClient {
    fn label(&self) -> String {
        self.url.clone()
    }

    async fn call(&mut self, arguments: Value) -> Result<Value, String> {
        self.next_id += 1;
        let reply = self
            .post(&json!({
                "jsonrpc": "2.0", "id": self.next_id, "method": "tools/call",
                "params": {"name": TOOL, "arguments": arguments}
            }))
            .await?
            .ok_or("the remote gave no answer")?;
        if let Some(error) = reply.get("error") {
            let message = error["message"].as_str().unwrap_or("unknown");
            return Err(
                if message.contains("Unknown tool") || message.contains(TOOL) {
                    format!("the ax remote server does not know {TOOL}; update ax on the server ({message})")
                } else {
                    format!("remote error: {message}")
                },
            );
        }
        let result = &reply["result"];
        if result["isError"] == true {
            return Err(format!(
                "the ax remote server refused: {}",
                result["content"][0]["text"]
                    .as_str()
                    .unwrap_or("no reason given")
            ));
        }
        result
            .get("structuredContent")
            .cloned()
            .or_else(|| {
                result["content"][0]["text"]
                    .as_str()
                    .and_then(|t| serde_json::from_str(t).ok())
            })
            .ok_or_else(|| "the remote answer has no content".to_string())
    }
}

/// Sends every attachment of `m` that the server does not have yet.
async fn upload_files(remote: &mut impl Transport, m: &Stored) -> Result<usize, String> {
    let mut sent = 0;
    for att in m
        .envelope
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let path = att["path"].as_str().unwrap_or("");
        let sha = att["sha256"].as_str().unwrap_or("");
        let file = super::attachment_file(m.id(), path)?;
        let bytes = std::fs::read(&file).map_err(|e| format!("{path}: {e}"))?;
        let size = bytes.len();
        let mut offset = 0;
        loop {
            let end = (offset + CHUNK).min(size);
            let answer = remote
                .call(json!({
                    "action": "put_file",
                    "messageId": m.id(),
                    "path": path,
                    "sha256": sha,
                    "size": size,
                    "offset": offset,
                    "dataBase64": b64().encode(&bytes[offset..end]),
                }))
                .await?;
            if answer["complete"] == true {
                break;
            }
            let received = answer["received"].as_u64().unwrap_or(end as u64) as usize;
            if received <= offset {
                return Err(format!(
                    "{path}: the remote did not take the chunk at {offset}"
                ));
            }
            offset = received;
        }
        sent += 1;
    }
    Ok(sent)
}

/// Fetches every attachment of a pulled envelope into this machine's store.
async fn download_files(remote: &mut impl Transport, envelope: &Value) -> Result<usize, String> {
    let id = envelope["message_id"].as_str().unwrap_or("");
    let mut got = 0;
    for att in envelope
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let path = att["path"].as_str().unwrap_or("");
        let sha = att["sha256"].as_str().unwrap_or("");
        let dest = super::attachment_file(id, path)?;
        if dest.exists() && super::sha256_file(&dest)? == sha {
            continue;
        }
        let part = incoming_file(id, path)?;
        let dir = part.parent().expect("incoming folder");
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut out =
            std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let mut offset = 0u64;
        loop {
            let answer = remote
                .call(json!({ "action": "get_file", "messageId": id, "path": path, "offset": offset }))
                .await?;
            let size = answer["size"].as_u64().unwrap_or(0);
            if size > super::MAX_ATTACHMENT_BYTES {
                return Err(format!(
                    "{path} is {size} bytes; an attachment is at most 20 MB"
                ));
            }
            let data = b64()
                .decode(answer["dataBase64"].as_str().unwrap_or(""))
                .map_err(|e| format!("{path}: {e}"))?;
            out.write_all(&data)
                .map_err(|e| format!("{}: {e}", part.display()))?;
            offset += data.len() as u64;
            if answer["done"] == true || offset >= size {
                break;
            }
            if data.is_empty() {
                return Err(format!(
                    "{path}: the remote sent an empty chunk at {offset}"
                ));
            }
        }
        drop(out);
        if super::sha256_file(&part)? != sha {
            let _ = std::fs::remove_file(&part);
            return Err(format!("attachment checksum differs: {path}"));
        }
        let target = dest.parent().expect("attachment folder");
        std::fs::create_dir_all(target).map_err(|e| format!("{}: {e}", target.display()))?;
        std::fs::rename(&part, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        let _ = std::fs::remove_dir(dir);
        got += 1;
    }
    Ok(got)
}

fn count(answer: &Value, part: &str, key: &str) -> usize {
    answer[part][key].as_u64().unwrap_or(0) as usize
}

/// Sends the messages and receipts this machine has that the remote has not
/// seen from it yet (after the push cursor), then moves the cursor.
pub async fn push(pool: &SqlitePool, remote: &mut impl Transport) -> Result<Value, String> {
    let label = remote.label();
    let mut c = store::cursor(pool, &label).await?;
    let (mut stored, mut known, mut files) = (0, 0, 0);
    let mut rejected: Vec<Value> = Vec::new();
    loop {
        let batch = store::list(
            pool,
            &store::Query {
                since: Some(c.pushed_seq),
                thread: None,
                limit: Some(200),
            },
        )
        .await?;
        if batch.is_empty() {
            break;
        }
        let mut chunk: Vec<&Stored> = Vec::new();
        let mut bytes = 0;
        for m in &batch {
            let size = m.envelope.to_string().len();
            if size > PUSH_BYTES {
                rejected.push(json!({ "messageId": m.id(), "error": "too large to push (more than 96 KB of JSON)" }));
                if chunk.is_empty() {
                    c.pushed_seq = m.seq;
                    continue;
                }
            }
            if !chunk.is_empty() && bytes + size > PUSH_BYTES {
                let answer = send_messages(remote, &chunk, &mut files).await?;
                stored += count(&answer, "messages", "stored");
                known += count(&answer, "messages", "known");
                rejected.extend(
                    answer["messages"]["rejected"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default(),
                );
                c.pushed_seq = chunk.last().map_or(c.pushed_seq, |m| m.seq);
                store::save_cursor(pool, &label, &c).await?;
                chunk.clear();
                bytes = 0;
            }
            if size <= PUSH_BYTES {
                chunk.push(m);
                bytes += size;
            }
        }
        if !chunk.is_empty() {
            let answer = send_messages(remote, &chunk, &mut files).await?;
            stored += count(&answer, "messages", "stored");
            known += count(&answer, "messages", "known");
            rejected.extend(
                answer["messages"]["rejected"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        c.pushed_seq = batch.last().map_or(c.pushed_seq, |m| m.seq);
        store::save_cursor(pool, &label, &c).await?;
    }
    let (mut r_stored, mut r_known) = (0, 0);
    loop {
        let receipts = store::receipts_after(pool, c.pushed_receipt, 500).await?;
        let Some(last) = receipts.last().map(|r| r.pos) else {
            break;
        };
        let list: Vec<&store::Receipt> = receipts.iter().map(|r| &r.receipt).collect();
        let answer = remote
            .call(json!({ "action": "push", "receipts": list }))
            .await?;
        r_stored += count(&answer, "receipts", "stored");
        r_known += count(&answer, "receipts", "known");
        rejected.extend(
            answer["receipts"]["rejected"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
        );
        c.pushed_receipt = last;
        store::save_cursor(pool, &label, &c).await?;
    }
    let mut text = format!(
        "Pushed to {label}: {stored} new message(s) ({known} already there), {files} attachment(s), {r_stored} new receipt(s) ({r_known} already there)."
    );
    push_rejections(&mut text, &rejected);
    Ok(json!({
        "remote": label,
        "messages": { "stored": stored, "known": known },
        "attachments": files,
        "receipts": { "stored": r_stored, "known": r_known },
        "rejected": rejected,
        "cursor": c,
        "text": text,
    }))
}

async fn send_messages(
    remote: &mut impl Transport,
    chunk: &[&Stored],
    files: &mut usize,
) -> Result<Value, String> {
    for m in chunk {
        *files += upload_files(remote, m).await?;
    }
    let envelopes: Vec<&Value> = chunk.iter().map(|m| &m.envelope).collect();
    remote
        .call(json!({ "action": "push", "messages": envelopes }))
        .await
}

fn push_rejections(text: &mut String, rejected: &[Value]) {
    if rejected.is_empty() {
        return;
    }
    text.push_str(&format!("\nRejected {}:", rejected.len()));
    for r in rejected.iter().take(20) {
        text.push_str(&format!(
            "\n  {}{}: {}",
            r["messageId"].as_str().unwrap_or("?"),
            r["agent"]
                .as_str()
                .map(|a| format!(" ({a})"))
                .unwrap_or_default(),
            r["error"].as_str().unwrap_or("")
        ));
    }
}

/// Fetches what the remote has after the pull cursor and stores it here with
/// `Origin::Remote`, then moves the cursor.
pub async fn pull(pool: &SqlitePool, remote: &mut impl Transport) -> Result<Value, String> {
    let label = remote.label();
    let mut c: Cursor = store::cursor(pool, &label).await?;
    let (mut stored, mut known, mut files, mut r_stored, mut r_known) = (0, 0, 0, 0, 0);
    let mut rejected: Vec<Value> = Vec::new();
    loop {
        let answer = remote
            .call(json!({
                "action": "pull",
                "sinceSeq": c.pulled_seq,
                "sinceReceipt": c.pulled_receipt,
            }))
            .await?;
        let messages: Vec<Value> = answer["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| m["envelope"].clone())
            .collect();
        let mut fresh = Vec::new();
        for envelope in messages {
            let id = envelope["message_id"].as_str().unwrap_or("").to_string();
            if store::exists(pool, &id).await? {
                known += 1;
                continue;
            }
            match download_files(remote, &envelope).await {
                Ok(n) => {
                    files += n;
                    fresh.push(envelope);
                }
                Err(e) => {
                    super::drop_orphan_attachments(pool, &id).await;
                    rejected.push(json!({ "messageId": id, "error": e }));
                }
            }
        }
        let fresh = Value::Array(fresh);
        let (s, k, r) = store_messages(pool, Some(&fresh), Origin::Remote).await;
        stored += s;
        known += k;
        rejected.extend(r);
        let (s, k, r) = store_receipts(pool, answer.get("receipts"), Origin::Remote).await;
        r_stored += s;
        r_known += k;
        rejected.extend(r);
        let last_seq = answer["lastSeq"].as_i64().unwrap_or(c.pulled_seq);
        let last_receipt = answer["lastReceipt"].as_i64().unwrap_or(c.pulled_receipt);
        let moved = last_seq > c.pulled_seq || last_receipt > c.pulled_receipt;
        c.pulled_seq = c.pulled_seq.max(last_seq);
        c.pulled_receipt = c.pulled_receipt.max(last_receipt);
        store::save_cursor(pool, &label, &c).await?;
        if answer["more"] != true || !moved {
            break;
        }
    }
    let mut text = format!(
        "Pulled from {label}: {stored} new message(s) ({known} already here), {files} attachment(s), {r_stored} new receipt(s) ({r_known} already here)."
    );
    push_rejections(&mut text, &rejected);
    if stored > 0 {
        text.push_str("\nPulled messages are stored as origin remote; an approval among them is shown, never counted as the user's word here.");
    }
    Ok(json!({
        "remote": label,
        "messages": { "stored": stored, "known": known },
        "attachments": files,
        "receipts": { "stored": r_stored, "known": r_known },
        "rejected": rejected,
        "cursor": c,
        "text": text,
    }))
}

/// Push or pull with `target`.
pub async fn transfer(pool: &SqlitePool, action: &str, target: &Target) -> Result<Value, String> {
    let mut client = McpClient::connect(target).await?;
    let mut answer = match action {
        "push" => push(pool, &mut client).await?,
        "pull" => pull(pool, &mut client).await?,
        other => return Err(format!("{other} is not push or pull")),
    };
    answer["via"] = json!(target.source);
    Ok(answer)
}

/// The error when no remote server is configured.
pub fn no_remote(action: &str) -> String {
    format!(
        "no ax remote server is configured for ax bridge {action}: sign in once with ax mcp remote login <https://host/mcp/<project>>, or pass --remote <url> (MCP: remote) with --key-env <VAR> holding an API key, or set AX_BRIDGE_REMOTE"
    )
}

//! Import of the claude.ai data export (Settings → Privacy → Export data).
//!
//! The export is a zip with `conversations.json` (and `users.json`,
//! `projects.json` and more, which are not read). Each conversation has a
//! `uuid`, a `name`, `created_at`/`updated_at` and `chat_messages`; each message
//! has a `uuid`, a `sender` (`human` or `assistant`), `created_at`, its words in
//! `text` and/or `content` blocks (`{"type":"text","text":...}`), and
//! `attachments`/`files`. Anthropic does not document the format, so every field
//! is optional here: unknown fields are ignored, a message without words is
//! skipped, and a missing time falls back to the conversation's.
//!
//! Only conversations about a project are imported. A conversation goes to the
//! project whose path or repository it names; one that is about ax but names no
//! project waits in the "Unassigned" bucket (home store) until someone assigns
//! it. Each request with its answer becomes a turn (source `claude.ai`) in that
//! project's `.ax/history.db`; importing again adds only what is new.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;

use crate::session_registry::{
    record_turn_end_with, record_turn_start_with, register_session_with, turn_with,
    RegisterSession, TurnStart,
};

/// Source and agent name of imported claude.ai chats.
pub const SOURCE: &str = "claude.ai";
/// Largest export this importer reads (the zip, or `conversations.json` in it).
const MAX_BYTES: u64 = 512 * 1024 * 1024;
/// Most bytes of one conversation entry (the store's own limit).
const ENTRY_BYTES: usize = 8_000;

/// Words that tie a conversation to ax itself.
const AX_TERMS: &[&str] = &[
    "ax_preflight",
    "ax_explore",
    "ax_session",
    "ax_history",
    "ax_recall",
    "ax-mcp",
    "ax mcp",
    "ax-cli",
    "ax-usage",
    "ax-admin",
    "ax admin",
    "ax.json",
    ".ax/",
    "ax init",
    "ax index",
    "getax",
];

/// One request and the answer to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportTurn {
    /// Uuid of the request message.
    pub id: String,
    pub at_ms: i64,
    pub end_ms: i64,
    pub prompt: String,
    pub answer: String,
}

/// One conversation of the export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportConversation {
    pub uuid: String,
    pub title: String,
    pub created_ms: i64,
    pub turns: Vec<ExportTurn>,
}

/// Counts for one project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCounts {
    pub conversations: usize,
    pub turns: usize,
    /// Turns not yet in the project's history (all of them are written unless dry run).
    pub new_turns: usize,
}

/// What an import did, or (dry run) would do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportImportReport {
    pub dry_run: bool,
    /// Conversations in the export.
    pub conversations: usize,
    /// Conversations about no project and not about ax: left out.
    pub skipped: usize,
    /// Per project root.
    pub projects: BTreeMap<String, ProjectCounts>,
    /// About ax, but no project named: waiting to be assigned.
    pub unassigned: ProjectCounts,
}

/// A conversation in the Unassigned bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnassignedConversation {
    pub uuid: String,
    pub title: String,
    pub created_at_ms: i64,
    pub turns: i64,
    pub imported_at_ms: i64,
}

fn time_ms(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::String(s) => chrono::DateTime::parse_from_rfc3339(s.trim())
            .ok()
            .map(|t| t.timestamp_millis()),
        Value::Number(n) => n
            .as_i64()
            .map(|n| if n < 100_000_000_000 { n * 1000 } else { n }),
        _ => None,
    }
}

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// The words of a message: its `content` text blocks, else its `text`, plus the
/// names of its attachments and files.
fn message_text(message: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(blocks) = message.get("content").and_then(Value::as_array) {
        for block in blocks {
            let kind = block.get("type").and_then(Value::as_str).unwrap_or("text");
            if kind == "text" {
                if let Some(text) = str_field(block, "text") {
                    parts.push(text.to_string());
                }
            }
        }
    }
    if parts.is_empty() {
        if let Some(text) = str_field(message, "text") {
            parts.push(text.to_string());
        }
    }
    for key in ["attachments", "files"] {
        for item in message
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = str_field(item, "file_name").or_else(|| str_field(item, "name"));
            if let Some(name) = name {
                let line = format!("[attachment: {name}]");
                if !parts.contains(&line) {
                    parts.push(line);
                }
            }
        }
    }
    parts.join("\n\n")
}

/// A claude.ai project export also holds the app's own notices (`kind`
/// `status`, `activity`, `message_routed`, `thread_*`, `error`, ...): progress
/// lines and routing, not words of the chat. A message without a `kind`, or
/// with `widget`, `text` or `message`, is part of the chat.
fn is_notice(message: &Value) -> bool {
    match message.get("kind").and_then(Value::as_str) {
        None => false,
        Some(kind) => !matches!(kind, "widget" | "text" | "message" | "onboarding"),
    }
}

/// The conversations of a parsed `conversations.json` (an array, or an object
/// holding one under `conversations`). Entries without a uuid are left out.
pub fn parse_conversations(root: &Value) -> Vec<ExportConversation> {
    let list = match root {
        Value::Array(list) => list.as_slice(),
        Value::Object(map) => map
            .get("conversations")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice),
        _ => &[],
    };
    let mut out = Vec::new();
    for conversation in list {
        let Some(uuid) = str_field(conversation, "uuid").or_else(|| str_field(conversation, "id"))
        else {
            continue;
        };
        let created_ms = time_ms(conversation.get("created_at"))
            .or_else(|| time_ms(conversation.get("updated_at")))
            .unwrap_or(0);
        let mut turns: Vec<ExportTurn> = Vec::new();
        let messages = conversation
            .get("chat_messages")
            .or_else(|| conversation.get("messages"))
            .and_then(Value::as_array);
        for (index, message) in messages.into_iter().flatten().enumerate() {
            if is_notice(message) {
                continue;
            }
            let text = message_text(message);
            if text.trim().is_empty() {
                continue;
            }
            let at = time_ms(message.get("created_at"))
                .or_else(|| time_ms(message.get("updated_at")))
                .unwrap_or(created_ms);
            let sender = message
                .get("sender")
                .or_else(|| message.get("role"))
                .and_then(Value::as_str)
                .unwrap_or("human");
            if matches!(sender, "assistant" | "claude" | "model") {
                if let Some(turn) = turns.last_mut() {
                    if !turn.answer.is_empty() {
                        turn.answer.push_str("\n\n");
                    }
                    turn.answer.push_str(&text);
                    turn.end_ms = turn.end_ms.max(at);
                }
                continue;
            }
            let id = str_field(message, "uuid")
                .map(str::to_string)
                .unwrap_or_else(|| format!("{uuid}-{index}"));
            turns.push(ExportTurn {
                id,
                at_ms: at,
                end_ms: at,
                prompt: text,
                answer: String::new(),
            });
        }
        let title = str_field(conversation, "name")
            .map(str::to_string)
            .or_else(|| {
                turns
                    .first()
                    .map(|t| crate::session_registry::summary_line(&t.prompt))
            })
            .unwrap_or_else(|| "claude.ai chat".into());
        out.push(ExportConversation {
            uuid: uuid.to_string(),
            title,
            created_ms,
            turns,
        });
    }
    out
}

/// Reads `conversations.json` from an export zip, or the file itself.
pub fn read_export_bytes(bytes: &[u8]) -> Result<Value, String> {
    if bytes.starts_with(b"PK") {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .map_err(|e| format!("not a readable zip: {e}"))?;
        let name = (0..archive.len())
            .filter_map(|i| {
                archive
                    .by_index(i)
                    .ok()
                    .and_then(|f| f.name().ok().map(|n| n.to_string()))
            })
            .find(|n| n == "conversations.json" || n.ends_with("/conversations.json"))
            .ok_or("the export has no conversations.json")?;
        let file = archive.by_name(&name).map_err(|e| e.to_string())?;
        let mut text = Vec::new();
        file.take(MAX_BYTES)
            .read_to_end(&mut text)
            .map_err(|e| format!("conversations.json: {e}"))?;
        return serde_json::from_slice(&text).map_err(|e| format!("conversations.json: {e}"));
    }
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(text).map_err(|e| format!("not a claude.ai export: {e}"))
}

/// Reads an export zip or a `conversations.json` from disk.
pub fn read_export(path: &Path) -> Result<Vec<ExportConversation>, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .len();
    if size > MAX_BYTES {
        return Err(format!("{} is larger than 512 MB", path.display()));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(parse_conversations(&read_export_bytes(&bytes)?))
}

fn conversation_text(conversation: &ExportConversation) -> String {
    let mut text = conversation.title.to_lowercase();
    for turn in &conversation.turns {
        text.push('\n');
        text.push_str(&turn.prompt.to_lowercase());
        text.push('\n');
        text.push_str(&turn.answer.to_lowercase());
    }
    text
}

fn holds_word(text: &str, word: &str) -> usize {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    text.match_indices(word)
        .filter(|(at, _)| {
            let before = text[..*at].chars().next_back();
            let after = text[at + word.len()..].chars().next();
            !before.is_some_and(is_word) && !after.is_some_and(is_word)
        })
        .count()
}

/// How strongly `conversation` names the project at `root`: its path (or the
/// path from the home folder), a repository url ending in its name, its name in
/// the title, or its name in the text.
fn project_score(text: &str, title: &str, root: &Path) -> u32 {
    let path = root.to_string_lossy().to_lowercase();
    let mut score = 0;
    if !path.is_empty() && text.contains(&path) {
        score += 10;
    }
    if let Some(home) = ax_utils::paths::home_dir() {
        if let Ok(rel) = root.strip_prefix(&home) {
            let tilde = format!("~/{}", rel.to_string_lossy().to_lowercase());
            if tilde.len() > 2 && text.contains(&tilde) {
                score += 10;
            }
        }
    }
    let Some(name) = root.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
        return score;
    };
    if text.contains(&format!("/{name}.git")) || text.contains(&format!("/{name}\n")) {
        score += 5;
    }
    // A short name ("ax") is too common a word to count on its own.
    if name.chars().count() >= 3 {
        if holds_word(&title.to_lowercase(), &name) > 0 {
            score += 3;
        }
        score += holds_word(text, &name).min(3) as u32;
    }
    score
}

/// Where a conversation goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    Project(PathBuf),
    Unassigned,
    Skipped,
}

/// The project a conversation belongs to among `candidates`. With `only`
/// (`--project`), every conversation goes to that project.
pub fn place(
    conversation: &ExportConversation,
    candidates: &[PathBuf],
    only: Option<&Path>,
) -> Placement {
    let text = conversation_text(conversation);
    let about_ax = AX_TERMS.iter().any(|t| text.contains(t));
    if let Some(project) = only {
        // `--project` decides: every conversation of the export goes there (an
        // export of one claude.ai project is about that project throughout).
        return Placement::Project(project.to_path_buf());
    }
    let mut best: Option<(u32, &PathBuf)> = None;
    for root in candidates {
        let score = project_score(&text, &conversation.title, root);
        if score >= 3 && best.is_none_or(|(b, _)| score > b) {
            best = Some((score, root));
        }
    }
    match best {
        Some((_, root)) => Placement::Project(root.clone()),
        None if about_ax
            || candidates
                .iter()
                .any(|r| project_score(&text, &conversation.title, r) > 0) =>
        {
            Placement::Unassigned
        }
        None => Placement::Skipped,
    }
}

fn session_id(uuid: &str) -> String {
    format!("cai_{uuid}")
}

fn turn_id(id: &str) -> String {
    format!("cai_{id}")
}

async fn append_text(
    pool: &SqlitePool,
    conversation: &str,
    kind: &str,
    text: &str,
    at_ms: i64,
) -> Result<(), String> {
    let text = crate::redact::redact_text(text);
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut cut = rest.len().min(ENTRY_BYTES);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (part, tail) = rest.split_at(cut);
        rest = tail;
        if !part.trim().is_empty() {
            crate::durable::append_entry_at(pool, conversation, kind, part, at_ms).await?;
        }
    }
    Ok(())
}

/// Writes one conversation into `pool` as the project at `root`. Returns the
/// turns it had and the turns that were new. With `dry_run`, only counts.
async fn write_conversation(
    pool: &SqlitePool,
    root: &Path,
    conversation: &ExportConversation,
    dry_run: bool,
) -> Result<(usize, usize), String> {
    let project = crate::context_cache::project_scope(root);
    let session = session_id(&conversation.uuid);
    // A session deleted on purpose is not imported again.
    if crate::session_registry::is_deleted_with(pool, &project, &session).await? {
        return Ok((conversation.turns.len(), 0));
    }
    let mut fresh = 0;
    for turn in &conversation.turns {
        let id = turn_id(&turn.id);
        if turn_with(pool, &project, &session, &id).await?.is_some() {
            continue;
        }
        fresh += 1;
        if dry_run {
            continue;
        }
        if fresh == 1 {
            register_session_with(
                pool,
                &project,
                RegisterSession {
                    session_id: session.clone(),
                    source: SOURCE.into(),
                    agent: Some(SOURCE.into()),
                    external_chat_id: Some(conversation.uuid.clone()),
                    title: Some(conversation.title.clone()),
                    at_ms: Some(conversation.created_ms.min(turn.at_ms).max(0)),
                    origin: Some("recovered".into()),
                    ..RegisterSession::default()
                },
            )
            .await?;
        }
        record_turn_start_with(
            pool,
            &project,
            TurnStart {
                session_id: session.clone(),
                turn_id: id.clone(),
                prompt: turn.prompt.clone(),
                agent: Some(SOURCE.into()),
                agent_turn_id: Some(turn.id.clone()),
                source: SOURCE.into(),
                started_at_ms: turn.at_ms,
                origin: Some("recovered".into()),
                source_dir: None,
            },
        )
        .await?;
        record_turn_end_with(pool, &project, &session, &id, "finished", None, turn.end_ms).await?;
        let durable = crate::durable::project_conversation(pool, root, &session).await?;
        append_text(pool, &durable, "user", &turn.prompt, turn.at_ms).await?;
        if !turn.answer.trim().is_empty() {
            append_text(pool, &durable, "assistant", &turn.answer, turn.end_ms).await?;
        }
    }
    Ok((conversation.turns.len(), fresh))
}

fn conversation_json(conversation: &ExportConversation) -> Value {
    serde_json::json!({
        "uuid": conversation.uuid,
        "name": conversation.title,
        "created_ms": conversation.created_ms,
        "turns": conversation.turns.iter().map(|t| serde_json::json!({
            "id": t.id, "at_ms": t.at_ms, "end_ms": t.end_ms, "prompt": t.prompt, "answer": t.answer,
        })).collect::<Vec<_>>(),
    })
}

fn conversation_from_json(value: &Value) -> Option<ExportConversation> {
    let turns = value
        .get("turns")?
        .as_array()?
        .iter()
        .filter_map(|t| {
            Some(ExportTurn {
                id: t.get("id")?.as_str()?.to_string(),
                at_ms: t.get("at_ms")?.as_i64()?,
                end_ms: t.get("end_ms")?.as_i64()?,
                prompt: t.get("prompt")?.as_str()?.to_string(),
                answer: t.get("answer")?.as_str()?.to_string(),
            })
        })
        .collect();
    Some(ExportConversation {
        uuid: value.get("uuid")?.as_str()?.to_string(),
        title: value.get("name")?.as_str()?.to_string(),
        created_ms: value.get("created_ms")?.as_i64()?,
        turns,
    })
}

async fn park(home: &SqlitePool, conversation: &ExportConversation) -> Result<bool, String> {
    let done = sqlx::query(
        "INSERT INTO ax_import_unassigned (conversation_uuid, source, title, created_at_ms, turns, body_json, imported_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(conversation_uuid) DO UPDATE SET title = excluded.title, turns = excluded.turns, body_json = excluded.body_json",
    )
    .bind(&conversation.uuid)
    .bind(SOURCE)
    .bind(&conversation.title)
    .bind(conversation.created_ms)
    .bind(conversation.turns.len() as i64)
    .bind(conversation_json(conversation).to_string())
    .bind(chrono::Utc::now().timestamp_millis())
    .execute(home)
    .await
    .map_err(|e| e.to_string())?;
    Ok(done.rows_affected() > 0)
}

/// Imports `conversations` (from [`read_export`]). `candidates` are the known
/// project roots; `only` (`--project`) narrows them to one. With `dry_run`
/// nothing is written and the report says what would be.
pub async fn import_conversations(
    conversations: &[ExportConversation],
    candidates: &[PathBuf],
    only: Option<&Path>,
    dry_run: bool,
) -> Result<ExportImportReport, String> {
    let mut report = ExportImportReport {
        dry_run,
        conversations: conversations.len(),
        ..ExportImportReport::default()
    };
    let home = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    for conversation in conversations {
        match place(conversation, candidates, only) {
            Placement::Skipped => report.skipped += 1,
            Placement::Unassigned => {
                report.unassigned.conversations += 1;
                report.unassigned.turns += conversation.turns.len();
                let known: Option<i64> = sqlx::query_scalar(
                    "SELECT turns FROM ax_import_unassigned WHERE conversation_uuid = ?",
                )
                .bind(&conversation.uuid)
                .fetch_optional(&home)
                .await
                .map_err(|e| e.to_string())?;
                let known = known.unwrap_or(0).max(0) as usize;
                report.unassigned.new_turns += conversation.turns.len().saturating_sub(known);
                if !dry_run {
                    park(&home, conversation).await?;
                }
            }
            Placement::Project(root) => {
                let pool = if dry_run
                    && crate::project_store::active_store_path(&root).is_some_and(|p| !p.is_file())
                {
                    // A dry run creates no store: every turn is new there.
                    None
                } else {
                    Some(
                        crate::project_store::open_project_pool(&root)
                            .await
                            .map_err(|e| e.to_string())?,
                    )
                };
                let (turns, fresh) = match &pool {
                    Some(pool) => write_conversation(pool, &root, conversation, dry_run).await?,
                    None => (conversation.turns.len(), conversation.turns.len()),
                };
                let counts = report
                    .projects
                    .entry(crate::context_cache::project_scope(&root))
                    .or_default();
                counts.conversations += 1;
                counts.turns += turns;
                counts.new_turns += fresh;
            }
        }
    }
    Ok(report)
}

/// Imports an export file. See [`import_conversations`]; the candidates are
/// the projects this machine knows plus `only`.
pub async fn import_export(
    path: &Path,
    only: Option<&Path>,
    dry_run: bool,
) -> Result<ExportImportReport, String> {
    let conversations = read_export(path)?;
    let candidates = crate::project_store::known_project_roots().await;
    import_conversations(&conversations, &candidates, only, dry_run).await
}

/// Like [`import_export`], from the bytes of the file (an upload).
pub async fn import_export_bytes(
    bytes: &[u8],
    only: Option<&Path>,
    dry_run: bool,
) -> Result<ExportImportReport, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("the export is larger than 512 MB".into());
    }
    let conversations = parse_conversations(&read_export_bytes(bytes)?);
    let candidates = crate::project_store::known_project_roots().await;
    import_conversations(&conversations, &candidates, only, dry_run).await
}

/// The conversations waiting to be assigned to a project, newest first.
pub async fn list_unassigned() -> Result<Vec<UnassignedConversation>, String> {
    let home = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    let rows: Vec<(String, String, Option<i64>, i64, i64)> = sqlx::query_as(
        "SELECT conversation_uuid, title, created_at_ms, turns, imported_at_ms
         FROM ax_import_unassigned ORDER BY created_at_ms DESC",
    )
    .fetch_all(&home)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(
            |(uuid, title, created, turns, imported)| UnassignedConversation {
                uuid,
                title,
                created_at_ms: created.unwrap_or(0),
                turns,
                imported_at_ms: imported,
            },
        )
        .collect())
}

/// Moves an unassigned conversation into the history of the project at `root`
/// (`None` drops it from the bucket without importing). Returns the turns written.
pub async fn assign_unassigned(uuid: &str, root: Option<&Path>) -> Result<usize, String> {
    let home = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT source, body_json FROM ax_import_unassigned WHERE conversation_uuid = ?",
    )
    .bind(uuid)
    .fetch_optional(&home)
    .await
    .map_err(|e| e.to_string())?;
    let (source, body) = row.ok_or_else(|| format!("no unassigned conversation {uuid}"))?;
    let mut written = 0;
    if let Some(root) = root {
        if crate::project_store::history_db_path(root).is_none() {
            return Err(format!("{} is not an ax project", root.display()));
        }
    }
    if let (Some(root), true) = (root, source.starts_with("import:")) {
        // A vendor chat the chat import parked (chat_sources).
        let value: Value =
            serde_json::from_str(&body).map_err(|_| "the stored chat cannot be read")?;
        let pool = crate::project_store::open_project_pool(root)
            .await
            .map_err(|e| e.to_string())?;
        written = crate::chat_sources::write_parked(&pool, root, &value).await?;
        crate::chat_sources::remember_assignment(&home, &value, root).await?;
    } else if let Some(root) = root {
        let conversation = serde_json::from_str::<Value>(&body)
            .ok()
            .as_ref()
            .and_then(conversation_from_json)
            .ok_or("the stored conversation cannot be read")?;
        let pool = crate::project_store::open_project_pool(root)
            .await
            .map_err(|e| e.to_string())?;
        written = write_conversation(&pool, root, &conversation, false)
            .await?
            .1;
    }
    sqlx::query("DELETE FROM ax_import_unassigned WHERE conversation_uuid = ?")
        .bind(uuid)
        .execute(&home)
        .await
        .map_err(|e| e.to_string())?;
    Ok(written)
}

/// The report in words, one line per project.
pub fn format_report(report: &ExportImportReport) -> String {
    let verb = if report.dry_run {
        "Would import"
    } else {
        "Imported"
    };
    let mut lines = vec![format!(
        "{} conversation(s) in the export; {} about no project left out.",
        report.conversations, report.skipped
    )];
    for (project, counts) in &report.projects {
        lines.push(format!(
            "{verb} {} new turn(s) of {} in {} conversation(s) into {project}",
            counts.new_turns, counts.turns, counts.conversations
        ));
    }
    if report.unassigned.conversations > 0 {
        lines.push(format!(
            "Unassigned: {} conversation(s) with {} turn(s) about ax name no project; assign them in AX Admin > History or with ax_history action=assign.",
            report.unassigned.conversations, report.unassigned.turns
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::UsageDbEnv;

    /// A small export in the shape claude.ai writes, with the variations the
    /// parser must take: `content` blocks or only `text`, attachments, a message
    /// without a uuid or time, an unknown field.
    fn fixture(root: &Path) -> Value {
        serde_json::json!([
            {
                "uuid": "c-ax",
                "name": "Fix the history store",
                "created_at": "2026-11-02T09:00:00.000000Z",
                "updated_at": "2026-11-02T09:10:00.000000Z",
                "account": {"uuid": "acc"},
                "some_new_field": {"x": 1},
                "chat_messages": [
                    {"uuid": "m1", "sender": "human", "created_at": "2026-11-02T09:00:00Z",
                     "text": "", "content": [{"type": "text", "text": format!("In {} the ax_session notes vanish", root.display())}],
                     "attachments": [{"file_name": "log.txt", "extracted_content": "..."}], "files": []},
                    {"uuid": "m2", "sender": "assistant", "created_at": "2026-11-02T09:01:00Z",
                     "content": [{"type": "thinking", "thinking": "hmm"}, {"type": "text", "text": "Look at working_context.rs"}]},
                    {"sender": "human", "text": "And the cache?"},
                    {"uuid": "m4", "sender": "assistant", "created_at": "2026-11-02T09:05:00Z", "text": "It expires."}
                ]
            },
            {
                "uuid": "c-generic",
                "name": "Ax admin question",
                "created_at": "2026-11-03T10:00:00Z",
                "chat_messages": [
                    {"uuid": "g1", "sender": "human", "created_at": "2026-11-03T10:00:00Z", "text": "How does ax_preflight work?"},
                    {"uuid": "g2", "sender": "assistant", "created_at": "2026-11-03T10:00:05Z", "text": "It runs first."}
                ]
            },
            {
                "uuid": "c-project-export",
                "name": "Project thread",
                "created_at": "2026-11-05T10:00:00Z",
                "source": "claude.ai-project",
                "state": "open",
                "chat_messages": [
                    {"uuid": "p1", "sender": "human", "author": "Gary", "created_at": "2026-11-05T10:00:00Z", "text": "Plan the ax-mcp change"},
                    {"uuid": "p2", "sender": "assistant", "author": "agent", "kind": "status", "created_at": "2026-11-05T10:00:01Z", "text": "Reading the plan ✱"},
                    {"uuid": "p3", "sender": "assistant", "author": "agent", "kind": "message_routed", "created_at": "2026-11-05T10:00:02Z", "text": "Routed to a thread."},
                    {"uuid": "p4", "sender": "assistant", "author": "agent", "created_at": "2026-11-05T10:03:00Z", "text": "Here is the plan."},
                    {"uuid": "p5", "sender": "assistant", "author": "agent", "kind": "widget", "created_at": "2026-11-05T10:04:00Z", "text": "Choose a folder: Sent"}
                ]
            },
            {
                "uuid": "c-recipe",
                "name": "Pancakes",
                "created_at": "2026-11-04T10:00:00Z",
                "chat_messages": [{"uuid": "r1", "sender": "human", "text": "A pancake recipe please"}]
            },
            {"name": "no uuid, left out", "chat_messages": []}
        ])
    }

    #[test]
    fn the_parser_takes_content_blocks_text_attachments_and_missing_fields() {
        let parsed = parse_conversations(&fixture(Path::new("/work/demo")));
        assert_eq!(parsed.len(), 4);
        let first = &parsed[0];
        assert_eq!(first.title, "Fix the history store");
        assert_eq!(first.turns.len(), 2);
        assert!(first.turns[0].prompt.contains("ax_session notes vanish"));
        assert!(first.turns[0].prompt.contains("[attachment: log.txt]"));
        assert_eq!(first.turns[0].answer, "Look at working_context.rs");
        assert_eq!(first.turns[0].end_ms - first.turns[0].at_ms, 60_000);
        // No uuid and no time: a stable id and the conversation's time.
        assert_eq!(first.turns[1].id, "c-ax-2");
        assert_eq!(first.turns[1].at_ms, first.created_ms);
        assert_eq!(first.turns[1].answer, "It expires.");
    }

    #[test]
    fn notices_of_a_project_export_are_not_part_of_the_answer() {
        let parsed = parse_conversations(&fixture(Path::new("/x")));
        let thread = parsed
            .iter()
            .find(|c| c.uuid == "c-project-export")
            .unwrap();
        assert_eq!(thread.turns.len(), 1);
        assert_eq!(
            thread.turns[0].answer,
            "Here is the plan.\n\nChoose a folder: Sent"
        );
        assert_eq!(thread.turns[0].end_ms - thread.turns[0].at_ms, 240_000);
    }

    #[test]
    fn a_zip_export_is_read() {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("users.json", options).unwrap();
            std::io::Write::write_all(&mut zip, b"[]").unwrap();
            zip.start_file("conversations.json", options).unwrap();
            std::io::Write::write_all(&mut zip, fixture(Path::new("/x")).to_string().as_bytes())
                .unwrap();
            zip.finish().unwrap();
        }
        let value = read_export_bytes(buf.get_ref()).unwrap();
        assert_eq!(parse_conversations(&value).len(), 4);
    }

    #[tokio::test]
    async fn conversations_go_to_their_project_unassigned_or_are_left_out_once() {
        let _env = UsageDbEnv::new().await;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("demo-app");
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        let root = root.canonicalize().unwrap();
        let conversations = parse_conversations(&fixture(&root));
        let candidates = vec![root.clone()];

        let dry = import_conversations(&conversations, &candidates, None, true)
            .await
            .unwrap();
        assert!(dry.dry_run);
        assert_eq!(dry.skipped, 1);
        assert_eq!(dry.unassigned.conversations, 2);
        let scope = crate::context_cache::project_scope(&root);
        assert_eq!(dry.projects[&scope].new_turns, 2);
        assert!(
            !root.join(".ax/history.db").exists(),
            "a dry run writes nothing"
        );
        assert!(list_unassigned().await.unwrap().is_empty());

        let done = import_conversations(&conversations, &candidates, None, false)
            .await
            .unwrap();
        assert_eq!(done.projects[&scope].new_turns, 2);
        let sessions = crate::session_registry::list_sessions(&root, &Default::default())
            .await
            .unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].session_id, "cai_c-ax");
        assert_eq!(sessions[0].source, SOURCE);
        assert_eq!(sessions[0].title.as_deref(), Some("Fix the history store"));
        let turns = crate::session_registry::session_turn_records(&root, "cai_c-ax")
            .await
            .unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(
            turns[0].started_at_ms,
            chrono::DateTime::parse_from_rfc3339("2026-11-02T09:00:00Z")
                .unwrap()
                .timestamp_millis()
        );
        let unassigned = list_unassigned().await.unwrap();
        let ids: Vec<&str> = unassigned.iter().map(|c| c.uuid.as_str()).collect();
        assert_eq!(ids, ["c-project-export", "c-generic"]);

        // Again: nothing new.
        let again = import_conversations(&conversations, &candidates, None, false)
            .await
            .unwrap();
        assert_eq!(again.projects[&scope].new_turns, 0);
        assert_eq!(again.unassigned.new_turns, 0);

        // Assigning moves it into the project's history and out of the bucket.
        assert_eq!(
            assign_unassigned("c-generic", Some(&root)).await.unwrap(),
            1
        );
        assert_eq!(list_unassigned().await.unwrap().len(), 1);
        // Dropping removes it without importing.
        assert_eq!(
            assign_unassigned("c-project-export", None).await.unwrap(),
            0
        );
        assert!(list_unassigned().await.unwrap().is_empty());
        let sessions = crate::session_registry::list_sessions(&root, &Default::default())
            .await
            .unwrap();
        assert_eq!(sessions.len(), 2);
    }

    #[tokio::test]
    async fn with_a_project_named_every_conversation_goes_there() {
        let _env = UsageDbEnv::new().await;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("other");
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        let conversations = parse_conversations(&fixture(Path::new("/elsewhere/demo-app")));
        let report = import_conversations(&conversations, &[], Some(&root), true)
            .await
            .unwrap();
        let scope = crate::context_cache::project_scope(&root);
        assert_eq!(report.projects[&scope].conversations, 4);
        assert_eq!(report.skipped, 0);
        assert_eq!(report.unassigned.conversations, 0);
    }
}

//! Antigravity (the IDE and the `agy` CLI): every folder `~/.gemini/antigravity*`
//! keeps one chat per `brain/<id>/.system_generated/logs/transcript.jsonl`.
//!
//! A line is one step: `source` (`USER_EXPLICIT`, `MODEL`, `SYSTEM`), `type`,
//! `created_at`, `content` and often `step_index`. A `USER_EXPLICIT` step is a
//! request; its text sits in `<USER_REQUEST>` with blocks the client added
//! (`<ADDITIONAL_METADATA>`, `<USER_SETTINGS_CHANGE>`), which go. A `MODEL`
//! step of type `PLANNER_RESPONSE` (or of no type) is what the agent said.
//! Left out: every other `MODEL` step (the transcript of a tool), `tool_calls`,
//! `thinking`, `SYSTEM` steps and with them the `CHECKPOINT` a compaction
//! writes, and the chats of subagents (named by a file in another chat's
//! `subagents/`).
//!
//! A long text is cut in this file and named in `truncated_fields`; the whole
//! text is then taken from `transcript_full.jsonl` beside it. The title comes
//! from `conversation_summaries.db` and the folder from
//! `cache/conversation_metadata.json` (IDE) or `cache/last_conversations.json`
//! (CLI). A chat neither file names has no folder.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    file_stamp, folder_of, rfc3339_ms, safety, short_hash, SessionData, SessionRef, SourceHome,
    Turns,
};

/// A step of a transcript: its `step_index` and `type`.
pub type StepKey = (i64, String);
/// Gives the uncut text of the steps it is asked for.
pub type WholeTexts<'a> = &'a dyn Fn(&HashSet<StepKey>) -> HashMap<StepKey, String>;

/// Blocks the client adds to a request.
const CLIENT_BLOCKS: &[&str] = &["ADDITIONAL_METADATA", "USER_SETTINGS_CHANGE"];

/// Every Antigravity folder; the IDE's is named even when it is not there.
pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    let base = home.home.join(".gemini");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&base)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with("antigravity"))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    if out.is_empty() {
        out.push(base.join("antigravity"));
    }
    out
}

const TITLES_SQL: &str = "SELECT CAST(conversation_id AS TEXT), CAST(title AS TEXT) \
     FROM conversation_summaries WHERE title IS NOT NULL AND title <> ''";

/// The titles Antigravity gave its chats; none when the file cannot be read.
async fn titles(root: &Path) -> HashMap<String, String> {
    let path = root.join("conversation_summaries.db");
    if std::fs::metadata(&path).map_or(0, |m| m.len()) == 0
        || safety::check_sql(TITLES_SQL).is_err()
    {
        return HashMap::new();
    }
    let Ok(db) = safety::open_sqlite(&path, true).await else {
        return HashMap::new();
    };
    sqlx::query_as::<_, (String, String)>(TITLES_SQL)
        .fetch_all(&db.pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(id, title)| (id, title.trim().to_string()))
        .filter(|(_, title)| !title.is_empty())
        .collect()
}

/// The folder of each chat the two cache files name.
fn folders(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let json = |name: &str| {
        safety::read_text(&root.join("cache").join(name))
            .ok()
            .and_then(|text| {
                serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok()
            })
    };
    if let Some(Value::Object(chats)) = json("conversation_metadata.json")
        .as_ref()
        .and_then(|v| v.get("conversations"))
    {
        for (id, chat) in chats {
            let folder = chat
                .pointer("/summary/WorkspaceURIs")
                .and_then(Value::as_array)
                .and_then(|uris| uris.iter().filter_map(Value::as_str).find_map(folder_of));
            if let Some(folder) = folder {
                out.push((id.clone(), folder));
            }
        }
    }
    if let Some(Value::Object(latest)) = json("last_conversations.json") {
        for (folder, id) in &latest {
            if let (Some(folder), Some(id)) = (folder_of(folder), id.as_str()) {
                out.push((id.to_string(), folder));
            }
        }
    }
    out
}

/// The ids of the chats that belong to a subagent.
fn subagents(root: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    let Ok(chats) = std::fs::read_dir(root.join("brain")) else {
        return out;
    };
    for chat in chats.flatten() {
        let dir = chat.path().join(".system_generated").join("subagents");
        let Ok(files) = std::fs::read_dir(dir) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_some_and(|e| e == "json") {
                if let Some(id) = path.file_stem().and_then(|s| s.to_str()) {
                    if chat.file_name().to_str() != Some(id) {
                        out.insert(id.to_string());
                    }
                }
            }
        }
    }
    out
}

pub async fn scan(home: &SourceHome, since_ms: Option<i64>) -> Vec<SessionRef> {
    let mut out = Vec::new();
    for root in roots(home) {
        let Ok(chats) = std::fs::read_dir(root.join("brain")) else {
            continue;
        };
        let subagents = subagents(&root);
        let titles = titles(&root).await;
        let folders = folders(&root);
        for chat in chats.flatten() {
            let Some(id) = chat.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let path = chat
                .path()
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl");
            if subagents.contains(&id) || !path.is_file() {
                continue;
            }
            let Some((mtime_ms, size)) = file_stamp(&path) else {
                continue;
            };
            if since_ms.is_some_and(|since| mtime_ms < since) {
                continue;
            }
            // The cache may name a chat by the start of its id.
            let cwd = folders
                .iter()
                .find(|(key, _)| !key.is_empty() && (key.starts_with(&id) || id.starts_with(key)))
                .map(|(_, folder)| folder.clone());
            out.push(SessionRef {
                title: titles.get(&id).cloned(),
                external_id: id,
                path,
                mtime_ms,
                size,
                cwd,
                updated_ms: Some(mtime_ms),
                ..SessionRef::default()
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

pub fn read(session: &SessionRef) -> Result<SessionData, String> {
    let text = safety::read_text(&session.path)?;
    let full = session.path.with_file_name("transcript_full.jsonl");
    let whole = |wanted: &HashSet<StepKey>| whole_texts(&full, wanted);
    Ok(parse_transcript(&text, &whole).into())
}

/// The whole `content` of the steps `wanted` names, from the full log.
fn whole_texts(path: &Path, wanted: &HashSet<StepKey>) -> HashMap<StepKey, String> {
    let mut out = HashMap::new();
    let Ok(text) = safety::read_text(path) else {
        return out;
    };
    for raw in text.lines() {
        // Most lines of the full log are tool output: only a wanted step is parsed.
        if !raw.contains("\"step_index\"") {
            continue;
        }
        let Ok(step) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')) else {
            continue;
        };
        let Some(key) = step_key(&step) else { continue };
        if wanted.contains(&key) {
            if let Some(content) = step.get("content").and_then(Value::as_str) {
                out.insert(key, content.to_string());
            }
        }
    }
    out
}

fn step_key(step: &Value) -> Option<StepKey> {
    Some((
        step.get("step_index")?.as_i64()?,
        step.get("type")?.as_str()?.to_string(),
    ))
}

/// Whether a step is something said: a request, or the agent's own words.
fn spoken(step: &Value) -> Option<bool> {
    let kind = step.get("type").and_then(Value::as_str).unwrap_or("");
    match step.get("source").and_then(Value::as_str)? {
        "USER_EXPLICIT" => Some(true),
        "MODEL" if kind.is_empty() || kind == "PLANNER_RESPONSE" => Some(false),
        _ => None,
    }
}

/// What the person wrote in a request step.
pub fn request_text(content: &str) -> String {
    let mut text = content.to_string();
    for block in CLIENT_BLOCKS {
        let (open, close) = (format!("<{block}>"), format!("</{block}>"));
        while let Some(start) = text.find(&open) {
            let end = text[start..]
                .find(&close)
                .map_or(text.len(), |e| start + e + close.len());
            text.replace_range(start..end, "");
        }
    }
    let text = text
        .replace("<USER_REQUEST>", "\n")
        .replace("</USER_REQUEST>", "\n");
    text.lines()
        .filter(|line| {
            let line = line.trim();
            !line.starts_with("Comments on artifact URI:")
                && line != "The user has approved this document."
                && line != "The user has rejected this document."
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// The turns of a transcript. `whole` gives the uncut text of the steps it is
/// asked for.
pub fn parse_transcript(text: &str, whole: WholeTexts<'_>) -> Vec<super::ChatTurn> {
    let steps: Vec<Value> = text
        .lines()
        .filter_map(|raw| {
            serde_json::from_str::<Value>(raw.trim().trim_start_matches('\u{feff}')).ok()
        })
        .filter(|step| spoken(step).is_some())
        .collect();
    let cut: HashSet<StepKey> = steps
        .iter()
        .filter(|step| {
            step.get("truncated_fields")
                .and_then(Value::as_array)
                .is_some_and(|fields| fields.iter().any(|f| f.as_str() == Some("content")))
        })
        .filter_map(step_key)
        .collect();
    let uncut = if cut.is_empty() {
        HashMap::new()
    } else {
        whole(&cut)
    };
    let mut turns = Turns::default();
    let mut last_ms = 0;
    for (index, step) in steps.iter().enumerate() {
        let at = step
            .get("created_at")
            .and_then(Value::as_str)
            .and_then(rfc3339_ms)
            .unwrap_or(last_ms + 1);
        last_ms = at;
        let key = step_key(step);
        let content = key
            .as_ref()
            .and_then(|k| uncut.get(k))
            .map(String::as_str)
            .or_else(|| step.get("content").and_then(Value::as_str))
            .unwrap_or("");
        if spoken(step) == Some(true) {
            let text = request_text(content);
            let key = match key {
                Some((step_index, _)) => format!("s{step_index}"),
                None => format!("L{index}-{}", short_hash(&text)),
            };
            turns.request(key, at, &text);
        } else {
            turns.answer(at, content);
        }
    }
    turns.finish()
}

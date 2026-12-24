//! JetBrains AI Assistant: every IDE keeps its settings in a folder of its own
//! (`JetBrains/IntelliJIdea2026.2`, `JetBrains/PyCharm2026.1`, …) under
//! `~/Library/Application Support` on macOS, `%APPDATA%` on Windows and
//! `~/.config` on Linux.
//!
//! `workspace/<workspace id>.xml` holds the chats of one project, in
//! `<component name="ChatSessionStateTemp">`: one `SerializedChat` per chat
//! with a `uid`, a title, `modifiedAt` and its `SerializedChatMessage`s. A
//! message with `author` `Assistant` is what the assistant said; any other is
//! a request. The words are `displayContent`.
//!
//! An agent chat (`chatModelId` starts with `agent_`) keeps only its requests
//! there. What the agent did is in `aia-task-history/<uid>.events`: a first
//! line `AUI_EVENTS_V1`, then one base64 line per event. A
//! `ChatSessionUserPromptEvent` is a request; a `MarkdownBlockUpdatedEvent`
//! or `ResultBlockUpdatedEvent` is text of the agent, written in pieces that
//! share a `stepId`. Terminal, file and every other block is left out.
//!
//! The project of a workspace id is in `options/recentProjects.xml`. A chat
//! that ran an agent ax imports from its own store (Claude Code, Codex,
//! Copilot, opencode), named in `aia-task-history/<uid>.agentsession`, is
//! left out here. A chat keeps no time per message: its messages are a
//! millisecond apart from when it began.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde_json::Value;

use super::{file_stamp, safety, short_hash, ChatTurn, SessionData, SessionRef, SourceHome, Turns};

/// How a workspace file with chats is told from one without.
const CHATS_MARK: &str = "<component name=\"ChatSessionStateTemp\">";
/// Agents whose chats ax reads from their own store.
const OWN_STORE: &[&str] = &["claude-acp", "codex-acp", "github-copilot", "opencode"];
/// Most bytes of a workspace file read: one without chats is a few KB.
const MAX_WORKSPACE_BYTES: u64 = 64 * 1024 * 1024;

pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    vec![home.app_data.join("JetBrains")]
}

/// The `value` of `<option name="…" value="…"/>` directly under `node`.
fn option<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    option_node(node, name)?.attribute("value")
}

fn option_node<'a, 'i>(
    node: roxmltree::Node<'a, 'i>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'i>> {
    node.children()
        .find(|c| c.has_tag_name("option") && c.attribute("name") == Some(name))
}

fn number(node: roxmltree::Node<'_, '_>, name: &str) -> Option<i64> {
    option(node, name)?
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
}

/// One chat of a workspace file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub uid: String,
    pub title: Option<String>,
    /// Whether an agent ran in it.
    pub agent: bool,
    pub start_ms: i64,
    pub updated_ms: i64,
    pub turns: Vec<ChatTurn>,
}

/// The chats a workspace file holds.
pub fn parse_workspace(text: &str) -> Vec<Chat> {
    let Ok(doc) = roxmltree::Document::parse(text.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let Some(component) = doc.descendants().find(|n| {
        n.has_tag_name("component") && n.attribute("name") == Some("ChatSessionStateTemp")
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for chat in component
        .descendants()
        .filter(|n| n.has_tag_name("SerializedChat"))
    {
        let Some(uid) = option(chat, "uid").map(str::trim).filter(|u| !u.is_empty()) else {
            continue;
        };
        let updated_ms = number(chat, "modifiedAt").unwrap_or(0);
        let start_ms = option_node(chat, "statisticInformation")
            .and_then(|info| {
                info.descendants()
                    .filter(|n| n.has_tag_name("ChatStatisticInformation"))
                    .find_map(|n| number(n, "timestamp"))
            })
            .unwrap_or(updated_ms);
        let title = option_node(chat, "title")
            .and_then(|t| {
                t.descendants()
                    .filter(|n| n.has_tag_name("SerializedChatTitle"))
                    .find_map(|n| option(n, "text"))
            })
            .and_then(|t| t.lines().next())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string);
        let mut turns = Turns::default();
        let messages = option_node(chat, "messages")
            .into_iter()
            .flat_map(|m| m.descendants())
            .filter(|n| n.has_tag_name("SerializedChatMessage"));
        for (index, message) in messages.enumerate() {
            let said = ["displayContent", "internalContent"]
                .iter()
                .filter_map(|name| option(message, name))
                .map(str::trim)
                .find(|t| !t.is_empty())
                .unwrap_or("");
            let at = start_ms + index as i64;
            if option(message, "author") == Some("Assistant") {
                turns.answer(at, said);
            } else {
                let key = option(message, "uid")
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                    .map_or_else(|| format!("m{index}-{}", short_hash(said)), str::to_string);
                turns.request(key, at, said);
            }
        }
        let mut turns = turns.finish();
        if let Some(last) = turns.last_mut() {
            if !last.answer.is_empty() {
                last.end_ms = last.end_ms.max(updated_ms);
            }
        }
        out.push(Chat {
            uid: uid.to_string(),
            title,
            agent: option(chat, "chatModelId").is_some_and(|m| m.starts_with("agent_")),
            start_ms,
            updated_ms,
            turns,
        });
    }
    out
}

/// The part of a class name after its last dot.
fn short_name(value: Option<&Value>) -> &str {
    let name = value.and_then(Value::as_str).unwrap_or("");
    name.rsplit('.').next().unwrap_or(name)
}

/// `text` without the `<additional_context>` blocks the IDE adds to a result.
fn without_context(text: &str) -> String {
    let mut text = text.to_string();
    while let Some(start) = text.find("<additional_context>") {
        let end = text[start..]
            .find("</additional_context>")
            .map_or(text.len(), |e| start + e + "</additional_context>".len());
        text.replace_range(start..end, "");
    }
    text
}

/// The turns of an agent chat's task file. `start_ms` is when the chat began.
pub fn parse_events(text: &str, start_ms: i64) -> Vec<ChatTurn> {
    let engine = base64::engine::general_purpose::STANDARD_NO_PAD;
    let mut turns = Turns::default();
    // What the agent said since the last request: one text per block.
    let mut blocks: Vec<(String, String)> = Vec::new();
    let mut at = start_ms;
    for (index, raw) in text.lines().enumerate() {
        let raw = raw.trim().trim_start_matches('\u{feff}');
        if raw.is_empty() || raw == "AUI_EVENTS_V1" {
            continue;
        }
        let Some(event) = engine
            .decode(raw.trim_end_matches('='))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        else {
            continue;
        };
        let now = start_ms + index as i64;
        match short_name(event.get("type")) {
            "ChatSessionUserPromptEvent" => {
                for (_, said) in blocks.drain(..) {
                    turns.answer(at, &said);
                }
                let prompt = event.get("prompt").and_then(Value::as_str).unwrap_or("");
                turns.request(format!("e{index}-{}", short_hash(prompt)), now, prompt);
                at = now;
            }
            "ChatSessionMessageBlockEvent" => {
                let Some(block) = event.get("event") else {
                    continue;
                };
                let text_of = |name: &str| block.get(name).and_then(Value::as_str).unwrap_or("");
                let step = text_of("stepId");
                let (piece, whole) = match short_name(block.get("kind")) {
                    "MarkdownBlockUpdatedEvent" => (
                        text_of("textChunk").to_string(),
                        text_of("text").to_string(),
                    ),
                    "ResultBlockUpdatedEvent" => {
                        (String::new(), without_context(text_of("result")))
                    }
                    _ => continue,
                };
                let open = blocks
                    .iter_mut()
                    .find(|(id, _)| !step.is_empty() && id == step);
                match open {
                    Some((_, said)) if !whole.is_empty() => *said = whole,
                    Some((_, said)) => said.push_str(&piece),
                    None => {
                        let said = if whole.is_empty() { piece } else { whole };
                        blocks.push((step.to_string(), said));
                    }
                }
                at = now;
            }
            _ => {}
        }
    }
    for (_, said) in blocks {
        turns.answer(at, &said);
    }
    turns.finish()
}

/// The project folder of each workspace id, from `options/recentProjects.xml`.
pub fn projects(text: &str, home: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(doc) = roxmltree::Document::parse(text.trim_start_matches('\u{feff}')) else {
        return out;
    };
    for entry in doc.descendants().filter(|n| n.has_tag_name("entry")) {
        let Some(folder) = entry.attribute("key") else {
            continue;
        };
        let folder = folder.replace("$USER_HOME$", &home.display().to_string());
        for info in entry
            .descendants()
            .filter(|n| n.has_tag_name("RecentProjectMetaInfo"))
        {
            if let Some(id) = info.attribute("projectWorkspaceId") {
                out.insert(id.to_string(), folder.clone());
            }
        }
    }
    out
}

/// The agent a chat ran, from `<uid>.agentsession` (`acp.registry.<agent>:<its session>`).
fn agent_of(history: &Path, uid: &str) -> Option<String> {
    let text = safety::read_text(&history.join(format!("{uid}.agentsession"))).ok()?;
    let agent = text.trim().split(':').next()?;
    Some(
        agent
            .strip_prefix("acp.registry.")
            .unwrap_or(agent)
            .to_string(),
    )
}

/// Every chat of every IDE, with its turns already read.
pub fn scan(home: &SourceHome, since_ms: Option<i64>) -> Vec<SessionRef> {
    let mut out = Vec::new();
    for root in roots(home) {
        let Ok(products) = std::fs::read_dir(&root) else {
            continue;
        };
        for product in products.flatten() {
            let product = product.path();
            let Ok(files) = std::fs::read_dir(product.join("workspace")) else {
                continue;
            };
            let history = product.join("aia-task-history");
            let mut folders: Option<HashMap<String, String>> = None;
            for file in files.flatten() {
                let path = file.path();
                let Some((file_ms, size)) = file_stamp(&path) else {
                    continue;
                };
                if path.extension().is_none_or(|e| e != "xml")
                    || size as u64 > MAX_WORKSPACE_BYTES
                    || since_ms.is_some_and(|since| file_ms < since)
                {
                    continue;
                }
                let Ok(text) = safety::read_text(&path) else {
                    continue;
                };
                if !text.contains(CHATS_MARK) {
                    continue;
                }
                let folders = folders.get_or_insert_with(|| {
                    safety::read_text(&product.join("options").join("recentProjects.xml"))
                        .map(|text| projects(&text, &home.home))
                        .unwrap_or_default()
                });
                let cwd = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|id| folders.get(id))
                    .and_then(|f| super::folder_of(f));
                for chat in parse_workspace(&text) {
                    let mut turns = chat.turns;
                    let mut size = turns.len() as i64;
                    if chat.agent {
                        if agent_of(&history, &chat.uid)
                            .is_some_and(|agent| OWN_STORE.contains(&agent.as_str()))
                        {
                            continue;
                        }
                        let events = history.join(format!("{}.events", chat.uid));
                        if let Ok(log) = safety::read_text(&events) {
                            let read = parse_events(&log, chat.start_ms);
                            if !read.is_empty() {
                                turns = read;
                                size = log.len() as i64;
                            }
                        }
                    }
                    let updated = if chat.updated_ms > 0 {
                        chat.updated_ms
                    } else {
                        file_ms
                    };
                    if since_ms.is_some_and(|since| updated < since) {
                        continue;
                    }
                    out.push(SessionRef {
                        external_id: chat.uid,
                        path: path.clone(),
                        mtime_ms: updated,
                        size,
                        cwd: cwd.clone(),
                        updated_ms: Some(updated),
                        title: chat.title,
                        preloaded: Some(turns),
                        ..SessionRef::default()
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| (&a.path, &a.external_id).cmp(&(&b.path, &b.external_id)));
    out
}

/// The scan reads every chat; a session without its turns has none.
pub fn read(_session: &SessionRef) -> Result<SessionData, String> {
    Ok(SessionData::default())
}

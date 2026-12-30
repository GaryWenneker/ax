//! Preflight quality: how good the context of each `ax_preflight` call was.
//!
//! A preflight reply is split into items (rules, skills, rule pointers,
//! memories, indexed source snippets, conversation-cache entries and other
//! content blocks). The calls the agent made afterwards in the same turn —
//! the same session, up to its next preflight, at most [`TURN_MAX_MS`] later —
//! show which items it used and what it had to fetch itself.
//!
//! The scores, per call:
//!
//! - **Relevance** = used items / scored items. An item is *used* when a later
//!   call of the turn expanded it (`ax_expand` of a cache id), opened it
//!   (`ax_rules` / `ax_skill` / `ax_recall` with its id or name), touched its
//!   file (a graph call, `ax_guard` before an edit, or `ax_files` naming the
//!   path of a source snippet or cache entry), cited its id in its arguments,
//!   or named it in a `used` list: the next preflight's `used` argument, or
//!   `ax turn finish --used` (logged as an `ax_turn` call, so a hook-driven
//!   agent that never calls preflight again is scored too).
//! - **Noise** = (characters of unused items + characters of duplicates) /
//!   characters injected. A duplicate is an item sent twice in one reply, or a
//!   body of [`DUPLICATE_MIN_CHARS`] or more that the previous preflight of the
//!   same session already sent.
//! - **Missing** = fetches of the turn (`ax_recall`, `ax_explore`, `ax_node`,
//!   `ax_search`, `ax_history`, `ax_rules`, `ax_skill`, …) that matched no
//!   injected item: context the agent needed and preflight did not give.
//!   The missing share is missing / (missing + used items).
//! - **Size and latency**: tokens and characters the agent got, milliseconds.
//! - **Policy share** = characters of always-apply rules and skills and of
//!   rule pointers / characters injected. Those go with every turn whatever the prompt, and a
//!   later call cannot show they were followed, so they are sized here but not
//!   scored for relevance or noise (kind `policy`).
//!
//! Protocol lines (`<ax_chat>`, `<ax_ctx>`, `<ax_left_out>`, `<ax_budget>`, …)
//! are counted in the size but not scored. Rule pointers (`ref`, a name with
//! no body in `<ax_policy_refs>`) are policy overhead, like always-apply
//! bodies: preflight sends them with every turn as "still applies, not about
//! this prompt", so they count in the policy share, never for noise or
//! relevance. A later call that opens one still shows as its use.
//!
//! **What the agent did.** Most agents read, search and edit with their own
//! tools and answer straight from the preflight; the call log does not see
//! that. When the agent's transcript has the turn ([`crate::agent_activity`]),
//! its reads, edits, searches and text count too: an item is used when the
//! turn read, edited or named its file, or named its id (a rule
//! `modal-forms` also as `modal forms`). Files the agent read and searches it
//! made that no injected item covered count as missing. A turn with neither
//! a transcript nor a later ax call has no score (`evidence` = `none`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Row as _, SqlitePool};

pub use crate::agent_activity::TurnActivity;
use crate::agent_activity::{self, Anchor, CallStamp};

/// A turn ends at the next preflight of its session, or this long after the call.
pub const TURN_MAX_MS: i64 = 2 * 3_600_000;
/// The previous preflight counts for duplicates when it is at most this old.
pub const DUPLICATE_WINDOW_MS: i64 = 4 * 3_600_000;
/// Bodies this long or longer that an earlier preflight already sent are duplicates.
pub const DUPLICATE_MIN_CHARS: i64 = 200;
/// Later calls read per preflight call.
const LATER_CALLS_MAX: i64 = 400;
/// Characters of a later call's request preview that are matched.
const REQUEST_CHARS: i64 = 2_000;

/// Blocks that are protocol, not context: sized, never scored.
const META_TAGS: &[&str] = &[
    "ax_chat",
    "ax_ctx",
    "ax_left_out",
    "ax_budget",
    "ax_session_nudge",
    "ax_capture_hint",
    "ax_history_hint",
    "ax_model_pending",
    "ax_audits_note",
];

/// Tools whose call is a fetch of context: when it matches no injected item it is missing context.
pub const FETCH_TOOLS: &[&str] = &[
    "ax_recall",
    "ax_explore",
    "ax_node",
    "ax_search",
    "ax_context",
    "ax_callers",
    "ax_callees",
    "ax_impact",
    "ax_path",
    "ax_history",
    "ax_rules",
    "ax_skill",
    "ax_project_memory",
    "ax_files",
];

/// One item a preflight reply injected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InjectItem {
    /// rule, skill, ref (a rule or skill named without its body), memory,
    /// source (an indexed source snippet), ctx (a conversation-cache entry),
    /// block (other content) or meta (protocol lines).
    #[serde(rename = "k")]
    pub kind: String,
    pub id: String,
    /// Characters of the reply this item takes.
    #[serde(rename = "c")]
    pub chars: i64,
    /// Files the item is about (source snippets, cache entries).
    #[serde(rename = "f", default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

impl InjectItem {
    fn new(kind: &str, id: &str, chars: usize) -> Self {
        Self {
            kind: kind.to_string(),
            id: id.trim().to_string(),
            chars: chars as i64,
            files: Vec::new(),
        }
    }

    /// `kind:id`, the key the relevance gate and `used` feedback use.
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind, self.id)
    }

    pub fn scored(&self) -> bool {
        self.kind != "meta" && self.kind != "policy"
    }
}

/// The tag of a line that opens a block (`<ax_policy note=…>` → `ax_policy`).
fn opening_tag(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('<')?;
    if rest.starts_with('/') {
        return None;
    }
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let tag = &rest[..end];
    tag.starts_with("ax_").then_some(tag)
}

fn line_len(line: &str) -> usize {
    line.len() + 1
}

/// What item a heading line inside the policy opens.
fn heading_item(line: &str) -> Option<InjectItem> {
    let rest = line.strip_prefix("### ")?;
    if let Some(name) = rest.strip_prefix("skill:") {
        return Some(InjectItem::new("skill", name, 0));
    }
    if let Some(path) = rest.strip_prefix("Indexed source:") {
        let path = path.trim();
        let mut item = InjectItem::new("source", path, 0);
        item.files.push(strip_lines(path).to_string());
        return Some(item);
    }
    if rest.starts_with('[') {
        let close = rest.find(']')?;
        let id = rest[close + 1..].split_whitespace().next()?;
        return Some(InjectItem::new("rule", id, 0));
    }
    None
}

/// `src/a.rs:10-20` → `src/a.rs`.
fn strip_lines(path: &str) -> &str {
    match path.rfind(':') {
        Some(at)
            if path[at + 1..]
                .chars()
                .all(|c| c.is_ascii_digit() || c == '-') =>
        {
            &path[..at]
        }
        _ => path,
    }
}

/// `- ax_explore how x files=a.rs,b.rs id=c_1` → (id, files).
fn ctx_entry(line: &str) -> Option<(String, Vec<String>)> {
    let rest = line.strip_prefix("- ")?;
    let id = rest.rsplit_once(" id=")?.1.trim().to_string();
    let files = rest
        .split_whitespace()
        .find_map(|w| w.strip_prefix("files="))
        .map(|f| {
            f.split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    (!id.is_empty()).then_some((id, files))
}

/// The items of a preflight reply, in order, with the characters each takes.
/// Text between items (the `# Ax context` header, section headings) belongs
/// to no item.
pub fn parse_inject(text: &str) -> Vec<InjectItem> {
    parse_sections(text)
        .into_iter()
        .map(|(item, _)| item)
        .collect()
}

/// [`parse_inject`] with the text of each item.
pub fn parse_sections(text: &str) -> Vec<(InjectItem, String)> {
    #[derive(PartialEq)]
    enum Mode {
        Top,
        /// Inside `<ax_policy>`: rule and skill bodies.
        Policy,
        /// Inside `<ax_policy_refs>`: one pointer per line.
        Refs,
        /// Inside `<ax_session_context>`: one cache entry per line.
        Ctx,
        /// `## Relevant memories` list.
        Memories,
        /// Inside another tag until its close.
        Block(String),
    }
    let mut items: Vec<(InjectItem, String)> = Vec::new();
    let mut open: Option<(InjectItem, String)> = None;
    let mut mode = Mode::Top;
    // Inside `## Rules (always apply)` / `## Skills (always apply)` of the policy.
    let mut always = false;
    let close = |open: &mut Option<(InjectItem, String)>, items: &mut Vec<(InjectItem, String)>| {
        if let Some(item) = open.take() {
            items.push(item);
        }
    };
    for line in text.lines() {
        let len = line_len(line);
        match &mode {
            Mode::Refs => {
                if line.starts_with("</ax_policy_refs") {
                    mode = Mode::Top;
                } else if let Some(rest) = line.strip_prefix("- ") {
                    let id = rest.split([' ', '(']).next().unwrap_or("");
                    if !id.is_empty() {
                        items.push((InjectItem::new("ref", id, len), line.to_string()));
                    }
                }
                continue;
            }
            Mode::Ctx => {
                if line.starts_with("</ax_session_context") {
                    mode = Mode::Top;
                } else if let Some((id, files)) = ctx_entry(line) {
                    let mut item = InjectItem::new("ctx", &id, len);
                    item.files = files;
                    items.push((item, line.to_string()));
                }
                continue;
            }
            Mode::Block(tag) => {
                if let Some((item, body)) = open.as_mut() {
                    item.chars += len as i64;
                    body.push_str(line);
                    body.push('\n');
                }
                if line.contains(&format!("</{tag}>")) {
                    close(&mut open, &mut items);
                    mode = Mode::Top;
                }
                continue;
            }
            Mode::Memories => {
                if let Some(rest) = line.strip_prefix("- ") {
                    let id = rest.split_whitespace().next().unwrap_or("");
                    if !id.is_empty() {
                        items.push((InjectItem::new("memory", id, len), line.to_string()));
                    }
                    continue;
                }
                if line.trim().is_empty() {
                    continue;
                }
                mode = Mode::Top;
            }
            Mode::Policy => {
                if line.starts_with("</ax_policy") {
                    close(&mut open, &mut items);
                    mode = Mode::Top;
                    always = false;
                    continue;
                }
                if line.starts_with("## ") {
                    always = line.contains("(always apply)");
                }
                if let Some(item) = heading_item(line) {
                    close(&mut open, &mut items);
                    let mut item = item;
                    item.chars = len as i64;
                    if always && (item.kind == "rule" || item.kind == "skill") {
                        item.kind = "policy".into();
                    }
                    open = Some((item, format!("{line}\n")));
                } else if let Some((item, body)) = open.as_mut() {
                    item.chars += len as i64;
                    body.push_str(line);
                    body.push('\n');
                }
                continue;
            }
            Mode::Top => {}
        }
        // Top level.
        if let Some(tag) = opening_tag(line) {
            close(&mut open, &mut items);
            match tag {
                "ax_policy" => {
                    mode = Mode::Policy;
                    always = false;
                }
                "ax_policy_refs" => mode = Mode::Refs,
                "ax_session_context" => mode = Mode::Ctx,
                _ => {
                    let kind = if META_TAGS.contains(&tag) {
                        "meta"
                    } else {
                        "block"
                    };
                    let item = InjectItem::new(kind, tag, len);
                    if line.contains(&format!("</{tag}>")) {
                        items.push((item, line.to_string()));
                    } else {
                        open = Some((item, format!("{line}\n")));
                        mode = Mode::Block(tag.to_string());
                    }
                }
            }
            continue;
        }
        if line.starts_with("## Relevant memories") {
            close(&mut open, &mut items);
            mode = Mode::Memories;
            continue;
        }
        if let Some(item) = heading_item(line) {
            close(&mut open, &mut items);
            let mut item = item;
            item.chars = len as i64;
            open = Some((item, format!("{line}\n")));
            continue;
        }
        if let Some(title) = line.strip_prefix("## ") {
            // Another section at the top level (`## Index`, a period overview).
            close(&mut open, &mut items);
            let id = title
                .split(|c: char| !(c.is_alphanumeric() || c == ' '))
                .next()
                .unwrap_or(title)
                .trim()
                .to_ascii_lowercase()
                .replace(' ', "_");
            open = Some((InjectItem::new("block", &id, len), format!("{line}\n")));
            continue;
        }
        if let Some((item, body)) = open.as_mut() {
            item.chars += len as i64;
            body.push_str(line);
            body.push('\n');
        }
    }
    close(&mut open, &mut items);
    items.retain(|(i, _)| !i.id.is_empty());
    items
}

/// The manifest stored with a preflight call: its items as compact JSON.
/// `None` for any other tool, or a reply with no items.
pub fn manifest_json(tool: &str, text: &str) -> Option<String> {
    if tool != "ax_preflight" || text.trim().is_empty() {
        return None;
    }
    let items = parse_inject(text);
    if items.is_empty() {
        return None;
    }
    serde_json::to_string(&items).ok()
}

/// The items of a stored manifest.
pub fn manifest_from_json(raw: &str) -> Vec<InjectItem> {
    serde_json::from_str(raw).unwrap_or_default()
}

/// A call the agent made after the preflight, in the same turn.
#[derive(Debug, Clone, PartialEq)]
pub struct LaterCall {
    pub id: i64,
    pub tool: String,
    /// What the caller sent: JSON arguments or a command line.
    pub request: String,
    pub tokens: i64,
    /// The reply found nothing (`(no matches)`, `No memories match …`): a
    /// fetch preflight could not have given, so it is not missing context.
    pub empty: bool,
}

/// Whether a fetch reply (its first characters) says it found nothing.
pub fn empty_reply(reply: &str) -> bool {
    let head: String = reply.chars().take(300).collect::<String>().to_lowercase();
    let head = head.trim();
    head.contains("(no matches)")
        || head.starts_with("no memories match")
        || head.starts_with("no results")
        || head.contains("found 0 entry point")
        || head.contains("no matching symbol")
}

/// The values a call names: ids, names, queries and paths, lowercased.
pub fn call_targets(request: &str) -> Vec<String> {
    const KEYS: &[&str] = &[
        "id", "ids", "name", "cue", "query", "q", "path", "paths", "file", "files", "symbol",
        "target", "topic", "from", "to", "used",
    ];
    let mut out = Vec::new();
    let trimmed = request.trim();
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed) {
        for key in KEYS {
            match map.get(*key) {
                Some(Value::String(s)) => out.push(s.clone()),
                Some(Value::Array(list)) => {
                    out.extend(list.iter().filter_map(Value::as_str).map(str::to_string))
                }
                _ => {}
            }
        }
    } else {
        // A command line: the words after the command, flags and their names left out.
        let mut rest = Vec::new();
        for word in trimmed.split_whitespace().skip(1) {
            if word.starts_with("--") {
                continue;
            }
            rest.push(word.trim_matches(|c| c == '"' || c == '\'').to_string());
        }
        if !rest.is_empty() {
            out.push(rest.join(" "));
        }
    }
    out.into_iter()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

/// The block names a `used` argument lists (`rule:x,skill:y` or an array).
pub fn used_list(request: &str) -> Vec<String> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(request.trim()) else {
        // `ax preflight … --used rule:x,skill:y`
        let mut words = request.split_whitespace();
        while let Some(w) = words.next() {
            if w == "--used" {
                return words
                    .next()
                    .unwrap_or("")
                    .split(',')
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
        }
        return Vec::new();
    };
    match map.get("used") {
        Some(Value::String(s)) => s
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether `target` names `file`: the whole path, or its file name when that is distinctive.
fn names_file(target: &str, file: &str) -> bool {
    let file = file.to_lowercase();
    if file.is_empty() {
        return false;
    }
    if target.contains(&file) {
        return true;
    }
    let base = basename(&file);
    base.len() >= 6 && base.contains('.') && target.contains(base)
}

/// The tool a block is fetched with, when there is one.
fn block_tool(tag: &str) -> Option<&'static [&'static str]> {
    Some(match tag {
        "ax_working_context" => &["ax_session"],
        "ax_earlier" | "ax_history" | "ax_turns" | "ax_chats" => &["ax_history", "ax_specs"],
        "ax_audits" | "ax_audit" => &["ax_skill"],
        "ax_metamemory" | "ax_memories" => &["ax_recall"],
        "index" => &["ax_sync", "ax_status"],
        _ => return None,
    })
}

/// How a later call used an item, if it did.
fn use_of(item: &InjectItem, call: &LaterCall, targets: &[String]) -> Option<&'static str> {
    let id = item.id.to_lowercase();
    let exact = targets.iter().any(|t| t == &id);
    match item.kind.as_str() {
        "ctx" => {
            if call.tool == "ax_expand" && targets.iter().any(|t| t.contains(&id)) {
                return Some("expanded");
            }
            if item
                .files
                .iter()
                .any(|f| targets.iter().any(|t| names_file(t, f)))
            {
                return Some(if call.tool == "ax_guard" {
                    "edited its file"
                } else {
                    "opened its file"
                });
            }
        }
        "rule" | "ref" => {
            if exact && matches!(call.tool.as_str(), "ax_rules" | "ax_policy_manage") {
                return Some("opened");
            }
        }
        "skill" => {
            if exact && matches!(call.tool.as_str(), "ax_skill" | "ax_policy_manage") {
                return Some("opened");
            }
        }
        "memory" => {
            if matches!(call.tool.as_str(), "ax_recall" | "ax_memory_manage")
                && targets.iter().any(|t| t.contains(&id))
            {
                return Some("recalled");
            }
        }
        "source" => {
            if item
                .files
                .iter()
                .any(|f| targets.iter().any(|t| names_file(t, f)))
            {
                return Some(if call.tool == "ax_guard" {
                    "edited its file"
                } else {
                    "opened its file"
                });
            }
        }
        "block"
            if block_tool(&item.id).is_some_and(|tools| tools.contains(&call.tool.as_str())) =>
        {
            return Some("followed up");
        }
        _ => {}
    }
    // Cited: a distinctive id named anywhere in the call's arguments.
    if id.len() >= 6 && item.kind != "block" && call.request.to_lowercase().contains(&id) {
        return Some("cited");
    }
    None
}

fn id_forms(id: &str) -> Vec<String> {
    let id = id.to_lowercase();
    let mut out = vec![id.clone()];
    if id.contains('-') {
        out.push(id.replace('-', " "));
        out.push(id.replace('-', "_"));
    }
    out
}

/// Whether a transcript path is the agent's own scratch, not project context.
fn scratch_path(path: &str) -> bool {
    path.starts_with("/tmp/")
        || path.starts_with("/private/")
        || path.contains("/.claude/")
        || path.contains("/.ax/")
        || path.contains("/tool-results/")
}

/// What the agent's transcript shows of one turn: what it did, and the
/// distinctive terms of each item preflight sent (see [`item_terms`]).
#[derive(Debug, Clone, Default)]
pub struct TurnEvidence {
    pub activity: TurnActivity,
    /// Item key (`kind:id`, lowercased) → its distinctive terms.
    pub terms: HashMap<String, Vec<String>>,
}

/// Terms of an item's text an agent's actions would repeat when it followed
/// the item: `code spans` and file paths, lowercased. A term in more than two
/// items of the reply is too common to show which item was used.
pub fn item_terms(inject: &str) -> HashMap<String, Vec<String>> {
    let sections = parse_sections(inject);
    let mut per_item: Vec<(String, BTreeSet<String>)> = Vec::new();
    for (item, body) in &sections {
        let mut terms = BTreeSet::new();
        for (i, span) in body.split('`').enumerate() {
            if i % 2 == 1 {
                let t = span.trim().to_lowercase();
                if (4..=80).contains(&t.len())
                    && !t.chars().all(|c| c.is_ascii_digit() || c == '.')
                    && t.chars().any(|c| c.is_alphabetic())
                {
                    terms.insert(t);
                }
            }
        }
        for word in body.split_whitespace() {
            let w = word.trim_matches(|c: char| {
                !(c.is_alphanumeric() || c == '/' || c == '.' || c == '_' || c == '-')
            });
            // `crates/a/b.rs:120`: the file, not the line, is what a read names.
            let w = match w.rsplit_once(':') {
                Some((path, line)) if line.chars().all(|c| c.is_ascii_digit()) => path,
                _ => w,
            };
            if w.len() >= 6
                && w.contains('/')
                && w.rsplit('/').next().is_some_and(|b| b.contains('.'))
            {
                terms.insert(w.to_lowercase());
            }
        }
        per_item.push((item.key().to_lowercase(), terms));
    }
    let mut df: HashMap<String, usize> = HashMap::new();
    for (_, terms) in &per_item {
        for t in terms {
            *df.entry(t.clone()).or_default() += 1;
        }
    }
    per_item
        .into_iter()
        .map(|(key, terms)| {
            let kept = terms
                .into_iter()
                .filter(|t| df.get(t).copied().unwrap_or(0) <= 2)
                .collect();
            (key, kept)
        })
        .collect()
}

/// How the agent's own turn used an item, if it did.
fn use_in_turn(item: &InjectItem, ev: &TurnEvidence) -> Option<String> {
    if let Some(how) = use_in_activity(item, &ev.activity) {
        return Some(how.to_string());
    }
    let terms = ev.terms.get(&item.key().to_lowercase())?;
    terms
        .iter()
        .find(|t| ev.activity.text.contains(t.as_str()))
        .map(|t| format!("used `{}`", ax_utils_truncate(t, 40)))
}

fn use_in_activity(item: &InjectItem, turn: &TurnActivity) -> Option<&'static str> {
    match item.kind.as_str() {
        "ctx" | "source" => {
            for f in &item.files {
                if turn.edited.iter().any(|p| names_file(&p.to_lowercase(), f)) {
                    return Some("edited its file");
                }
            }
            for f in &item.files {
                if turn.read.iter().any(|p| names_file(&p.to_lowercase(), f)) {
                    return Some("read its file");
                }
            }
            if item.files.iter().any(|f| names_file(&turn.text, f)) {
                return Some("named its file");
            }
            None
        }
        "rule" | "ref" | "skill" | "memory" => {
            let id = item.id.to_lowercase();
            let distinctive = id.len() >= 6 || id.contains('-');
            (distinctive && id_forms(&id).iter().any(|f| turn.text.contains(f.as_str())))
                .then_some("named in the turn")
        }
        _ => None,
    }
}

/// One injected item with whether the turn used it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemVerdict {
    pub kind: String,
    pub id: String,
    pub chars: i64,
    pub scored: bool,
    pub used: bool,
    /// How: expanded, opened, recalled, opened its file, edited its file, cited, reported used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
    /// The call that used it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_call: Option<i64>,
    /// Sent twice in this reply, or a body the previous preflight already sent.
    pub duplicate: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// A fetch of the turn that matched no injected item.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MissingFetch {
    pub call_id: i64,
    pub tool: String,
    pub target: String,
    pub tokens: i64,
}

/// The scores of one preflight call. Ratios are 0..1; `None` when nothing was scored.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Quality {
    pub relevance: Option<f64>,
    pub noise: Option<f64>,
    pub missing_ratio: Option<f64>,
    /// Scored items, and how many of them the turn used.
    pub items: i64,
    pub used_items: i64,
    pub injected_chars: i64,
    pub noise_chars: i64,
    pub duplicate_chars: i64,
    pub missing: i64,
    pub missing_tokens: i64,
    /// Calls the agent made in the turn after this preflight.
    pub turn_calls: i64,
    /// Fetches whose reply found nothing: not counted as missing.
    pub empty_fetches: i64,
    /// Characters of always-apply rules and skills (kind `policy`): sized, not scored.
    pub policy_chars: i64,
    /// `policy_chars` / characters injected.
    pub policy_share: Option<f64>,
    /// False when nothing after the call shows what the agent did with it:
    /// no later ax call in its turn and no `used` list. Most agents read and
    /// edit with their own tools, which the call log does not see; such a
    /// turn has no relevance, noise or missing figure (it used to score 0 %
    /// relevance and 100 % noise).
    pub observed: bool,
    /// What the scores rest on: `transcript` (the agent's own record of the
    /// turn), `ax calls` (later ax calls and the `used` list only) or `none`.
    pub evidence: String,
    /// Files the turn read and edited with the agent's own tools (transcript only).
    pub read_files: i64,
    pub edited_files: i64,
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Score one preflight call.
///
/// `items`: what it injected. `earlier`: what the previous preflight of the
/// session injected (for duplicates). `later`: the calls of the turn after
/// it, oldest first. `reported`: the `used` list the next preflight carried.
/// `total_chars`: characters the agent got; 0 means the sum of the items.
pub fn score(
    items: &[InjectItem],
    earlier: &[InjectItem],
    later: &[LaterCall],
    reported: &[String],
    total_chars: i64,
    evidence: Option<&TurnEvidence>,
) -> (Quality, Vec<ItemVerdict>, Vec<MissingFetch>) {
    let evidence = evidence.filter(|e| !e.activity.is_empty());
    let turn = evidence.map(|e| &e.activity);
    let targets: Vec<Vec<String>> = later.iter().map(|c| call_targets(&c.request)).collect();
    let earlier_bodies: HashSet<String> = earlier
        .iter()
        .filter(|i| i.scored() && i.chars >= DUPLICATE_MIN_CHARS)
        .map(InjectItem::key)
        .collect();
    let reported: HashSet<String> = reported.iter().map(|s| s.to_lowercase()).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut matched_calls: BTreeSet<i64> = BTreeSet::new();
    let mut verdicts = Vec::with_capacity(items.len());
    for item in items {
        let key = item.key().to_lowercase();
        let duplicate = item.scored()
            && (!seen.insert(key.clone())
                || (item.chars >= DUPLICATE_MIN_CHARS && earlier_bodies.contains(&item.key())));
        let mut how = None;
        let mut by_call = None;
        if item.scored() {
            for (call, t) in later.iter().zip(&targets) {
                if let Some(h) = use_of(item, call, t) {
                    matched_calls.insert(call.id);
                    if how.is_none() {
                        how = Some(h.to_string());
                        by_call = Some(call.id);
                    }
                }
            }
            if how.is_none()
                && (reported.contains(&key)
                    || (item.kind == "ref"
                        && (reported.contains(&format!("rule:{}", item.id.to_lowercase()))
                            || reported.contains(&format!("skill:{}", item.id.to_lowercase())))))
            {
                how = Some("reported used".into());
            }
            if how.is_none() {
                how = evidence.and_then(|e| use_in_turn(item, e));
            }
        }
        verdicts.push(ItemVerdict {
            kind: item.kind.clone(),
            id: item.id.clone(),
            chars: item.chars,
            scored: item.scored(),
            used: how.is_some(),
            how,
            by_call,
            duplicate,
            files: item.files.clone(),
        });
    }
    // Fetches that matched nothing injected: missing context, each target once.
    let mut missing = Vec::new();
    let mut fetched: HashSet<(String, String)> = HashSet::new();
    let mut empty_fetches = 0;
    for (call, t) in later.iter().zip(&targets) {
        if !FETCH_TOOLS.contains(&call.tool.as_str()) || matched_calls.contains(&call.id) {
            continue;
        }
        if call.empty {
            empty_fetches += 1;
            continue;
        }
        let Some(target) = t.first() else { continue };
        if !fetched.insert((call.tool.clone(), target.clone())) {
            continue;
        }
        missing.push(MissingFetch {
            call_id: call.id,
            tool: call.tool.clone(),
            target: ax_utils_truncate(target, 120),
            tokens: call.tokens,
        });
    }
    // Reads and searches with the agent's own tools that no injected item covered.
    if let Some(t) = turn {
        let covered = |path: &str| {
            let path = path.to_lowercase();
            items
                .iter()
                .any(|i| i.files.iter().any(|f| names_file(&path, f)))
        };
        for path in &t.read {
            if scratch_path(path) || covered(path) {
                continue;
            }
            if fetched.insert(("Read".into(), path.to_lowercase())) {
                missing.push(MissingFetch {
                    call_id: 0,
                    tool: "Read".into(),
                    target: ax_utils_truncate(path, 120),
                    tokens: 0,
                });
            }
        }
        for search in &t.searches {
            if fetched.insert(("Grep".into(), search.to_lowercase())) {
                missing.push(MissingFetch {
                    call_id: 0,
                    tool: "Search".into(),
                    target: ax_utils_truncate(search, 120),
                    tokens: 0,
                });
            }
        }
    }
    let scored: Vec<&ItemVerdict> = verdicts.iter().filter(|v| v.scored).collect();
    // Rule pointers count for noise, not for relevance.
    let rated: Vec<&&ItemVerdict> = scored.iter().filter(|v| v.kind != "ref").collect();
    let used = rated.iter().filter(|v| v.used).count() as i64;
    let item_chars: i64 = verdicts.iter().map(|v| v.chars).sum();
    let injected = if total_chars > 0 {
        total_chars.max(item_chars)
    } else {
        item_chars
    };
    let duplicate_chars: i64 = scored.iter().filter(|v| v.duplicate).map(|v| v.chars).sum();
    // Rule pointers are mandatory policy overhead, not noise.
    let noise_chars: i64 = scored
        .iter()
        .filter(|v| v.kind != "ref")
        .filter(|v| !v.used || v.duplicate)
        .map(|v| v.chars)
        .sum();
    let missing_count = missing.len() as i64;
    let policy_chars: i64 = verdicts
        .iter()
        .filter(|v| v.kind == "policy" || v.kind == "ref")
        .map(|v| v.chars)
        .sum();
    let observed = !later.is_empty() || !reported.is_empty() || turn.is_some();
    let source = if turn.is_some() {
        "transcript"
    } else if observed {
        "ax calls"
    } else {
        "none"
    };
    let quality = Quality {
        relevance: (observed && !rated.is_empty())
            .then(|| round3(used as f64 / rated.len() as f64)),
        noise: (observed && injected > 0)
            .then(|| round3((noise_chars as f64 / injected as f64).min(1.0))),
        missing_ratio: (observed && used + missing_count > 0)
            .then(|| round3(missing_count as f64 / (used + missing_count) as f64)),
        items: rated.len() as i64,
        used_items: used,
        injected_chars: injected,
        noise_chars,
        duplicate_chars,
        missing: missing_count,
        missing_tokens: missing.iter().map(|m| m.tokens).sum(),
        turn_calls: later.len() as i64,
        empty_fetches,
        policy_chars,
        policy_share: (injected > 0)
            .then(|| round3((policy_chars as f64 / injected as f64).min(1.0))),
        observed,
        evidence: source.into(),
        read_files: turn.map_or(0, |t| t.read.len() as i64),
        edited_files: turn.map_or(0, |t| t.edited.len() as i64),
    };
    (quality, verdicts, missing)
}

fn ax_utils_truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}

// ---- reading the call log ------------------------------------------------

/// One scored preflight call, as a row of the list.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityRow {
    pub id: i64,
    /// Unix milliseconds.
    pub at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// The agent or client that called: from the session, else the transport.
    pub agent: String,
    pub transport: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    pub tokens: i64,
    pub chars: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// The relevance gate's own noise figure (share unrelated to the prompt), when recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate_noise: Option<f64>,
    /// True when no item manifest was stored: the items were read from the
    /// first 4 KB of the reply the log kept, so the scores cover only those.
    pub partial: bool,
    #[serde(flatten)]
    pub quality: Quality,
}

/// The turn a call belongs to.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRef {
    pub turn_id: String,
    pub seq: i64,
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_id: Option<String>,
    pub started_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
}

/// One preflight call with every item and every missing fetch.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityDetail {
    #[serde(flatten)]
    pub row: QualityRow,
    pub injected: Vec<ItemVerdict>,
    pub missing_fetches: Vec<MissingFetch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnRef>,
    /// The id of the next preflight of the session: where the turn ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_preflight: Option<i64>,
}

/// Averages over a set of calls.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Averages {
    pub calls: i64,
    pub relevance: Option<f64>,
    pub noise: Option<f64>,
    pub missing: Option<f64>,
    pub tokens: Option<f64>,
    pub duration_ms: Option<f64>,
    /// Average share of always-apply policy in what was injected (every call, observed or not).
    pub policy: Option<f64>,
    /// Calls whose items were read from the kept 4 KB only.
    pub partial_calls: i64,
    /// Calls whose turn shows what the agent did (see [`Quality::observed`]);
    /// relevance, noise and missing average over these only.
    pub observed_calls: i64,
    /// Calls scored from the agent's own transcript of the turn.
    pub transcript_calls: i64,
}

/// One slice of the trend: calls of one agent in one day or week.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrendBucket {
    /// Start of the slice, Unix milliseconds (UTC midnight; weeks start on Monday).
    pub start: i64,
    pub agent: String,
    #[serde(flatten)]
    pub averages: Averages,
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| round3(sum / n as f64))
}

/// Averages of `rows`.
pub fn averages(rows: &[&QualityRow]) -> Averages {
    Averages {
        calls: rows.len() as i64,
        relevance: mean(rows.iter().filter_map(|r| r.quality.relevance)),
        noise: mean(rows.iter().filter_map(|r| r.quality.noise)),
        missing: mean(rows.iter().filter_map(|r| r.quality.missing_ratio)),
        tokens: mean(rows.iter().map(|r| r.tokens as f64)).map(f64::round),
        duration_ms: mean(rows.iter().filter_map(|r| r.duration_ms.map(|d| d as f64)))
            .map(f64::round),
        policy: mean(rows.iter().filter_map(|r| r.quality.policy_share)),
        partial_calls: rows.iter().filter(|r| r.partial).count() as i64,
        observed_calls: rows.iter().filter(|r| r.quality.observed).count() as i64,
        transcript_calls: rows
            .iter()
            .filter(|r| r.quality.evidence == "transcript")
            .count() as i64,
    }
}

/// The start of the day (or of the Monday-based week) that `at` falls in, UTC.
pub fn bucket_start(at: i64, week: bool) -> i64 {
    const DAY: i64 = 86_400_000;
    let day = at.div_euclid(DAY) * DAY;
    if !week {
        return day;
    }
    // 1970-01-01 was a Thursday: day number 0 is weekday 3 counted from Monday.
    let weekday = (at.div_euclid(DAY) + 3).rem_euclid(7);
    day - weekday * DAY
}

/// The trend: per slice (and per agent when `by_agent`), the averages.
pub fn trend(rows: &[QualityRow], week: bool, by_agent: bool) -> Vec<TrendBucket> {
    let mut groups: BTreeMap<(i64, String), Vec<&QualityRow>> = BTreeMap::new();
    for row in rows {
        let agent = if by_agent {
            row.agent.clone()
        } else {
            "all".into()
        };
        groups
            .entry((bucket_start(row.at, week), agent))
            .or_default()
            .push(row);
    }
    groups
        .into_iter()
        .map(|((start, agent), rows)| TrendBucket {
            start,
            agent,
            averages: averages(&rows),
        })
        .collect()
}

async fn has_manifest_column(pool: &SqlitePool) -> bool {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM pragma_table_info('mcp_call_log') WHERE name = 'inject_items'",
    )
    .fetch_one(pool)
    .await
    .unwrap_or(0)
        > 0
}

const AGENT_SQL: &str = "COALESCE((SELECT COALESCE(s.agent, s.source) FROM ax_session s
     WHERE s.session_id = c.session_id OR s.external_chat_id = c.session_id
     ORDER BY s.agent IS NULL LIMIT 1), c.transport)";

/// What one preflight row of the call log holds.
#[derive(Clone)]
struct PreflightRow {
    id: i64,
    at: i64,
    session_id: Option<String>,
    agent: String,
    transport: String,
    prompt: Option<String>,
    tokens: i64,
    chars: i64,
    duration_ms: Option<i64>,
    gate_noise: Option<f64>,
    manifest: Option<String>,
    preview: Option<String>,
}

fn preflight_select(manifest: bool) -> String {
    format!(
        "SELECT c.id, c.created_at, c.session_id, {AGENT_SQL} AS agent, c.transport, c.prompt,
                c.response_tokens_est, c.response_chars, c.duration_ms, c.noise_ratio,
                {} AS inject_items, c.response_preview
         FROM mcp_call_log c",
        if manifest { "c.inject_items" } else { "NULL" }
    )
}

/// The preflight calls quality covers. A hook's `ax turn begin --agent …`
/// runs a preflight whose reply its host never shows the model (F-014): those
/// rows are left out, as `--no-preflight` would have avoided them. A hook passes
/// its host's own chat id; an agent at the CLI passes none or one ax issued
/// (`axs_…`), and reads the reply, so its `turn begin --agent` counts.
const PREFLIGHT_WHERE: &str =
    "c.project = ?1 AND c.tool = 'ax_preflight' AND c.internal = 0 AND c.ok = 1
     AND c.created_at >= ?2 AND (?3 IS NULL OR c.id < ?3)
     AND NOT (COALESCE(c.request_preview, '') LIKE 'turn begin%'
              AND c.request_preview LIKE '%--agent%'
              AND c.request_preview LIKE '%--session%'
              AND c.request_preview NOT LIKE '%--session_axs%')";

fn preflight_row(row: &sqlx::sqlite::SqliteRow) -> Result<PreflightRow, sqlx::Error> {
    Ok(PreflightRow {
        id: row.try_get(0)?,
        at: row.try_get(1)?,
        session_id: row
            .try_get::<Option<String>, _>(2)?
            .filter(|s| !s.trim().is_empty()),
        agent: row
            .try_get::<Option<String>, _>(3)?
            .unwrap_or_else(|| "mcp".into()),
        transport: row.try_get(4)?,
        prompt: row
            .try_get::<Option<String>, _>(5)?
            .filter(|p| !p.trim().is_empty()),
        tokens: row.try_get(6)?,
        chars: row.try_get(7)?,
        duration_ms: row.try_get(8)?,
        gate_noise: row.try_get(9)?,
        manifest: row.try_get(10)?,
        preview: row.try_get(11)?,
    })
}

/// The items of a stored call: its manifest, else what the kept preview shows.
fn items_of(manifest: Option<&str>, preview: Option<&str>) -> (Vec<InjectItem>, bool) {
    match manifest {
        Some(raw) if !raw.trim().is_empty() => (manifest_from_json(raw), false),
        _ => (parse_inject(preview.unwrap_or("")), true),
    }
}

/// The calls of the turn after preflight `id`, the `used` list of the next
/// preflight, and that preflight's id.
async fn turn_after(
    pool: &SqlitePool,
    project: &str,
    session: &str,
    id: i64,
    at: i64,
) -> Result<(Vec<LaterCall>, Vec<String>, Option<i64>), String> {
    let key = crate::project_key::project_key(project);
    let rows = sqlx::query(
        "SELECT id, tool, substr(COALESCE(request_preview, ''), 1, ?5), response_tokens_est,
                substr(COALESCE(response_preview, ''), 1, 300)
         FROM mcp_call_log
         WHERE session_id = ?1 AND +project = ?2 AND id > ?3 AND created_at <= ?4 AND internal = 0
         ORDER BY id LIMIT ?6",
    )
    .bind(session)
    .bind(&key)
    .bind(id)
    .bind(at + TURN_MAX_MS)
    .bind(REQUEST_CHARS)
    .bind(LATER_CALLS_MAX)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut later = Vec::new();
    let mut reported = Vec::new();
    for row in rows {
        let call = LaterCall {
            id: row.try_get(0).map_err(|e| e.to_string())?,
            tool: row.try_get(1).map_err(|e| e.to_string())?,
            request: row.try_get(2).map_err(|e| e.to_string())?,
            tokens: row.try_get(3).map_err(|e| e.to_string())?,
            empty: empty_reply(&row.try_get::<String, _>(4).map_err(|e| e.to_string())?),
        };
        if call.tool == "ax_preflight" {
            reported.extend(used_list(&call.request));
            return Ok((later, reported, Some(call.id)));
        }
        if call.tool == TURN_FEEDBACK_TOOL {
            // `ax turn finish --used`: feedback, not a call of the turn.
            reported.extend(used_list(&call.request));
            continue;
        }
        later.push(call);
    }
    Ok((later, reported, None))
}

/// The call-log tool of `ax turn finish --used` feedback.
pub const TURN_FEEDBACK_TOOL: &str = "ax_turn";

/// Log `ax turn finish --used` as a call of `session`, so preflight quality
/// counts the named blocks as used for the turn's preflight. Hook-driven
/// agents (Copilot) never send a next `ax_preflight` with `used`, so this is
/// their only way to report usage.
pub async fn record_turn_feedback(
    project: &std::path::Path,
    session: &str,
    turn_id: &str,
    used: &[String],
) -> Result<(), String> {
    if used.is_empty() || session.trim().is_empty() {
        return Ok(());
    }
    let request = serde_json::json!({
        "action": "finish",
        "turn": turn_id,
        "used": used.join(","),
    });
    // A finish that is sent again (a retry, a replay) is the same feedback once.
    let pool = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    let known: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM mcp_call_log
         WHERE session_id = ?1 AND tool = ?2 AND request_preview = ?3)",
    )
    .bind(session)
    .bind(TURN_FEEDBACK_TOOL)
    .bind(request.to_string())
    .fetch_one(&pool)
    .await
    .map_err(|e| e.to_string())?;
    if known {
        return Ok(());
    }
    crate::savings::record_mcp_call(crate::savings::McpCallRecord {
        tool: TURN_FEEDBACK_TOOL.into(),
        project: Some(project.display().to_string()),
        response_chars: 0,
        response_tokens_est: 0,
        counterfactual_files: None,
        counterfactual_exact_files: None,
        counterfactual_tokens_est: None,
        tokens_saved_est: None,
        duration_ms: None,
        ok: true,
        savings_eligible: false,
        response_preview: None,
        counterfactual_preview: None,
        transport: "cli".into(),
        internal: false,
        request_preview: Some(request.to_string()),
        session_id: Some(session.to_string()),
        prompt: None,
        follow_up: None,
        noise_ratio: None,
        inject_items: None,
    })
    .await
}

/// The items of the previous preflight of the session, when it is recent.
async fn earlier_items(
    pool: &SqlitePool,
    manifest: bool,
    project: &str,
    session: &str,
    id: i64,
    at: i64,
) -> Vec<InjectItem> {
    let key = crate::project_key::project_key(project);
    let sql = format!(
        "SELECT {}, response_preview FROM mcp_call_log
         WHERE session_id = ?1 AND +project = ?2 AND +tool = 'ax_preflight' AND id < ?3
           AND created_at >= ?4 AND ok = 1
         ORDER BY id DESC LIMIT 1",
        if manifest { "inject_items" } else { "NULL" }
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(session)
        .bind(&key)
        .bind(id)
        .bind(at - DUPLICATE_WINDOW_MS)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    let Some(row) = row else { return Vec::new() };
    let m: Option<String> = row.try_get(0).ok().flatten();
    let p: Option<String> = row.try_get(1).ok().flatten();
    items_of(m.as_deref(), p.as_deref()).0
}

async fn score_row(
    pool: &SqlitePool,
    manifest: bool,
    project: &str,
    mut row: PreflightRow,
    anchor: Option<&Anchor>,
) -> Result<(QualityRow, Vec<ItemVerdict>, Vec<MissingFetch>, Option<i64>), String> {
    let (items, partial) = items_of(row.manifest.as_deref(), row.preview.as_deref());
    let (later, reported, next, earlier) = match row.session_id.as_deref() {
        Some(session) => {
            let (later, reported, next) =
                turn_after(pool, project, session, row.id, row.at).await?;
            let earlier = earlier_items(pool, manifest, project, session, row.id, row.at).await;
            (later, reported, next, earlier)
        }
        None => (Vec::new(), Vec::new(), None, Vec::new()),
    };
    let total = if partial { 0 } else { row.chars };
    let evidence = anchor.map(|a| TurnEvidence {
        activity: a.turn.as_ref().clone(),
        terms: a.inject.as_deref().map(item_terms).unwrap_or_default(),
    });
    // The transport is a stand-in for an agent the session did not name.
    if let Some(a) = anchor.filter(|_| matches!(row.agent.as_str(), "mcp" | "cli" | "hook")) {
        row.agent = a.agent.to_string();
    }
    let (quality, verdicts, missing) = score(
        &items,
        &earlier,
        &later,
        &reported,
        total,
        evidence.as_ref(),
    );
    Ok((
        QualityRow {
            id: row.id,
            at: row.at,
            session_id: row.session_id,
            agent: row.agent,
            transport: row.transport,
            prompt: row.prompt.map(|p| ax_utils_truncate(&p, 240)),
            tokens: row.tokens,
            chars: row.chars,
            duration_ms: row.duration_ms,
            gate_noise: row.gate_noise,
            partial,
            quality,
        },
        verdicts,
        missing,
        next,
    ))
}

/// How many preflight calls of `project` since `since` (older than `before`) there are.
pub async fn quality_count_in(
    pool: &SqlitePool,
    project: &str,
    since: i64,
    before: Option<i64>,
) -> Result<i64, String> {
    sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM mcp_call_log c WHERE {PREFLIGHT_WHERE}"
    )))
    .bind(project)
    .bind(since)
    .bind(before)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())
}

/// A window of the scored preflight calls, newest first.
pub async fn quality_window_in(
    pool: &SqlitePool,
    project: &str,
    since: i64,
    before: Option<i64>,
    offset: i64,
    limit: i64,
) -> Result<Vec<QualityRow>, String> {
    // The window's ids first: settled calls come from the score table, and
    // only the others are read in full (with their replies), scored, and only
    // their transcripts read.
    let ids: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT c.id FROM mcp_call_log c WHERE {PREFLIGHT_WHERE} ORDER BY c.id DESC LIMIT ?4 OFFSET ?5"
    )))
    .bind(project)
    .bind(since)
    .bind(before)
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut stored = stored_scores(pool, &ids).await;
    let fresh_ids: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| !stored.contains_key(id))
        .collect();
    let manifest = has_manifest_column(pool).await;
    let mut fresh: Vec<PreflightRow> = Vec::with_capacity(fresh_ids.len());
    for chunk in fresh_ids.chunks(400) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "{} WHERE c.id IN ({marks}) ORDER BY c.id DESC",
            preflight_select(manifest)
        );
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for id in chunk {
            query = query.bind(id);
        }
        let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
        for row in &rows {
            fresh.push(preflight_row(row).map_err(|e| e.to_string())?);
        }
    }
    for (scored, _) in score_fresh(pool, project, manifest, fresh).await? {
        stored.insert(scored.id, scored);
    }
    Ok(ids
        .into_iter()
        .filter_map(|id| stored.remove(&id))
        .collect())
}

/// The version of the scoring that `preflight_quality_score` rows hold. Raise it
/// when [`score`] or [`score_row`] changes what they compute: rows of an older
/// version are then scored again.
const SCORE_VERSION: i64 = 1;

/// A call older than this has a finished turn, a written transcript and the
/// next preflight's `used` list, so its score is kept in `preflight_quality_score`.
const SETTLED_AFTER_MS: i64 = 30 * 60_000;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The stored scores of `rows` (of this scoring version), by call id. A store
/// that cannot be read means scoring every row, never a failed page.
async fn stored_scores(pool: &SqlitePool, ids: &[i64]) -> HashMap<i64, QualityRow> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(400) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT call_id, row_json FROM preflight_quality_score \
             WHERE version = ? AND call_id IN ({marks})"
        );
        let mut query =
            sqlx::query_as::<_, (i64, String)>(sqlx::AssertSqlSafe(sql)).bind(SCORE_VERSION);
        for id in chunk {
            query = query.bind(id);
        }
        let Ok(found) = query.fetch_all(pool).await else {
            return HashMap::new();
        };
        for (id, json) in found {
            if let Ok(row) = serde_json::from_str::<QualityRow>(&json) {
                out.insert(id, row);
            }
        }
    }
    out
}

/// Keeps the score of a settled call, with its rule and skill verdicts. A
/// failed write only means scoring it again.
async fn store_score(pool: &SqlitePool, project: &str, row: &QualityRow, items: &PolicyUse) {
    let Ok(json) = serde_json::to_string(row) else {
        return;
    };
    let items = serde_json::to_string(items).ok();
    let _ = sqlx::query(
        "INSERT OR REPLACE INTO preflight_quality_score (call_id, project, at, version, row_json, items_json) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(row.id)
    .bind(project)
    .bind(row.at)
    .bind(SCORE_VERSION)
    .bind(json)
    .bind(items)
    .execute(pool)
    .await;
}

/// Scores rows not in the score table yet, keeps the settled ones there, and
/// returns each with the rule and skill verdicts of its call.
async fn score_fresh(
    pool: &SqlitePool,
    project: &str,
    manifest: bool,
    fresh: Vec<PreflightRow>,
) -> Result<Vec<(QualityRow, PolicyUse)>, String> {
    let (anchors, matched) = transcript_turns(&fresh).await;
    let settled_before = now_ms() - SETTLED_AFTER_MS;
    let mut out = Vec::with_capacity(fresh.len());
    for row in fresh {
        let anchor = matched.get(&row.id).map(|&i| &anchors[i]);
        let (scored, verdicts, missing, _) =
            score_row(pool, manifest, project, row, anchor).await?;
        let items = PolicyUse::of(&verdicts, &missing);
        if scored.at < settled_before {
            store_score(pool, project, &scored, &items).await;
        }
        out.push((scored, items));
    }
    Ok(out)
}

/// The transcript preflights around `rows`, and which row each one made.
async fn transcript_turns(
    rows: &[PreflightRow],
) -> (Vec<Anchor>, std::collections::HashMap<i64, usize>) {
    let Some(first) = rows.iter().map(|r| r.at).min() else {
        return (Vec::new(), Default::default());
    };
    let since = first - 3_600_000;
    let anchors = tokio::task::spawn_blocking(move || agent_activity::anchors_since(since))
        .await
        .unwrap_or_default();
    let calls: Vec<CallStamp> = rows
        .iter()
        .map(|r| CallStamp {
            id: r.id,
            at: r.at,
            duration_ms: r.duration_ms.unwrap_or(0),
            session: r.session_id.clone(),
        })
        .collect();
    let matched = agent_activity::match_calls(&calls, &anchors);
    (anchors, matched)
}

/// Every scored preflight call since `since` (the newest `cap`), for the trend.
pub async fn quality_rows_since_in(
    pool: &SqlitePool,
    project: &str,
    since: i64,
    cap: i64,
) -> Result<Vec<QualityRow>, String> {
    let mut out = Vec::new();
    while (out.len() as i64) < cap {
        let want = (cap - out.len() as i64).min(500);
        let page = quality_window_in(pool, project, since, None, out.len() as i64, want).await?;
        let done = (page.len() as i64) < want;
        out.extend(page);
        if done {
            break;
        }
    }
    Ok(out)
}

/// One preflight call with its items, missing fetches and turn.
pub async fn quality_call_in(
    pool: &SqlitePool,
    project: &str,
    id: i64,
) -> Result<Option<QualityDetail>, String> {
    let manifest = has_manifest_column(pool).await;
    let sql = format!(
        "{} WHERE c.project = ?1 AND c.tool = 'ax_preflight' AND c.id = ?2",
        preflight_select(manifest)
    );
    let Some(row) = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(project)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let row = preflight_row(&row).map_err(|e| e.to_string())?;
    let (session, at) = (row.session_id.clone(), row.at);
    let (anchors, matched) = transcript_turns(std::slice::from_ref(&row)).await;
    let anchor = matched.get(&row.id).map(|&i| &anchors[i]);
    let (row, injected, missing_fetches, next_preflight) =
        score_row(pool, manifest, project, row, anchor).await?;
    let turn = match session {
        Some(session) => turn_of(pool, &session, at).await,
        None => None,
    };
    Ok(Some(QualityDetail {
        row,
        injected,
        missing_fetches,
        turn,
        next_preflight,
    }))
}

/// The registered turn of `session` that was running at `at`.
async fn turn_of(pool: &SqlitePool, session: &str, at: i64) -> Option<TurnRef> {
    let row = sqlx::query(
        "SELECT t.turn_id, t.seq, t.prompt_summary, t.memory_id, t.started_at_ms, t.ended_at_ms
         FROM ax_session_turn t
         WHERE (t.session_id = ?1 OR t.session_id IN
                (SELECT s.session_id FROM ax_session s WHERE s.external_chat_id = ?1))
           AND t.started_at_ms <= ?2 + 5000
         ORDER BY t.started_at_ms DESC LIMIT 1",
    )
    .bind(session)
    .bind(at)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()?;
    Some(TurnRef {
        turn_id: row.try_get(0).ok()?,
        seq: row.try_get(1).ok()?,
        prompt: row.try_get::<String, _>(2).ok().unwrap_or_default(),
        memory_id: row.try_get::<Option<String>, _>(3).ok().flatten(),
        started_at: row.try_get(4).ok()?,
        ended_at: row.try_get::<Option<i64>, _>(5).ok().flatten(),
    })
}

/// [`quality_count_in`] on the usage database.
pub async fn quality_count(project: &str, since: i64, before: Option<i64>) -> Result<i64, String> {
    let pool = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    quality_count_in(&pool, project, since, before).await
}

/// [`quality_window_in`] on the usage database.
pub async fn quality_window(
    project: &str,
    since: i64,
    before: Option<i64>,
    offset: i64,
    limit: i64,
) -> Result<Vec<QualityRow>, String> {
    let pool = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    quality_window_in(&pool, project, since, before, offset, limit).await
}

/// [`quality_rows_since_in`] on the usage database.
pub async fn quality_rows_since(
    project: &str,
    since: i64,
    cap: i64,
) -> Result<Vec<QualityRow>, String> {
    let pool = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    quality_rows_since_in(&pool, project, since, cap).await
}

/// [`quality_call_in`] on the usage database.
pub async fn quality_call(project: &str, id: i64) -> Result<Option<QualityDetail>, String> {
    let pool = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    quality_call_in(&pool, project, id).await
}

// ---- per rule and skill ----------------------------------------------------

/// The rule and skill part of one call's verdicts: what was kept per call in
/// `preflight_quality_score.items_json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PolicyUse {
    #[serde(default)]
    pub items: Vec<ItemVerdict>,
    /// `ax_rules` / `ax_skill` fetches of a rule or skill the call did not send.
    #[serde(default)]
    pub missed: Vec<MissingFetch>,
}

/// Item kinds that are rules and skills: a body (`rule`, `skill`), a name
/// without its body (`ref`) and always-apply policy (`policy`).
pub const POLICY_KINDS: &[&str] = &["rule", "skill", "ref", "policy"];

impl PolicyUse {
    pub fn of(verdicts: &[ItemVerdict], missing: &[MissingFetch]) -> PolicyUse {
        PolicyUse {
            items: verdicts
                .iter()
                .filter(|v| POLICY_KINDS.contains(&v.kind.as_str()))
                .cloned()
                .collect(),
            missed: missing
                .iter()
                .filter(|m| matches!(m.tool.as_str(), "ax_rules" | "ax_skill"))
                .cloned()
                .collect(),
        }
    }
}

/// How one rule or skill fared over a period.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemStat {
    pub id: String,
    /// rule or skill (`ref` when it was only ever named, never sent with its body).
    pub kind: String,
    /// Calls that sent its body (a `rule` or `skill` block, or always-apply policy).
    pub delivered_body: i64,
    /// Calls that named it without its body.
    pub delivered_pointer: i64,
    /// Calls with evidence of the turn (transcript or later ax calls) that sent it.
    pub scored: i64,
    /// Of those, the turns that used it (followed, opened, cited, its file touched, reported used).
    pub used: i64,
    /// Of those, the turns that opened its body with `ax_rules` / `ax_skill`.
    pub opened: i64,
    /// Turns that fetched it while the preflight had not sent it.
    pub missed: i64,
    /// Characters it took, over every call.
    pub chars: i64,
    /// `used / scored`; `None` when no turn with evidence had it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_rate: Option<f64>,
    /// Unix milliseconds of the newest call that sent or missed it.
    pub last_seen: i64,
    /// Calls that sent it, per agent.
    pub agents: std::collections::BTreeMap<String, i64>,
    /// How the turns used it, and how often.
    pub how: std::collections::BTreeMap<String, i64>,
}

/// Per rule and skill figures of the preflight calls of a period.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemStats {
    pub since: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    pub calls: i64,
    /// Calls with evidence of what the turn did.
    pub observed_calls: i64,
    /// Calls per agent.
    pub agents: std::collections::BTreeMap<String, i64>,
    /// The period had more calls than were read (the newest `cap`).
    pub capped: bool,
    pub items: Vec<ItemStat>,
}

fn stat_key(id: &str) -> String {
    let id = id.trim().to_lowercase();
    id.strip_prefix("rule:")
        .or_else(|| id.strip_prefix("skill:"))
        .map(str::to_string)
        .unwrap_or(id)
}

/// Adds one call to the per-item figures.
pub fn add_to_stats(
    stats: &mut std::collections::BTreeMap<String, ItemStat>,
    row: &QualityRow,
    items: &PolicyUse,
    agent_filter: Option<&str>,
) -> bool {
    if agent_filter.is_some_and(|a| a != row.agent) {
        return false;
    }
    let observed = row.quality.observed;
    let mut seen: HashSet<String> = HashSet::new();
    for v in &items.items {
        let key = stat_key(&v.id);
        if !seen.insert(key.clone()) {
            continue;
        }
        let entry = stats.entry(key.clone()).or_insert_with(|| ItemStat {
            id: key.clone(),
            kind: v.kind.clone(),
            ..ItemStat::default()
        });
        if entry.kind == "ref" && v.kind != "ref" {
            entry.kind = if v.kind == "policy" {
                "rule".into()
            } else {
                v.kind.clone()
            };
        } else if entry.kind == "policy" {
            entry.kind = "rule".into();
        }
        if v.kind == "ref" {
            entry.delivered_pointer += 1;
        } else {
            entry.delivered_body += 1;
        }
        entry.chars += v.chars;
        entry.last_seen = entry.last_seen.max(row.at);
        *entry.agents.entry(row.agent.clone()).or_default() += 1;
        if observed && v.scored {
            entry.scored += 1;
            if v.used {
                entry.used += 1;
                let how = v.how.clone().unwrap_or_else(|| "used".into());
                if how == "opened" {
                    entry.opened += 1;
                }
                *entry.how.entry(how).or_default() += 1;
            }
        }
    }
    for m in &items.missed {
        let key = stat_key(&m.target);
        if key.is_empty() || seen.contains(&key) || !seen.insert(key.clone()) {
            continue;
        }
        let entry = stats.entry(key.clone()).or_insert_with(|| ItemStat {
            id: key.clone(),
            kind: if m.tool == "ax_skill" {
                "skill"
            } else {
                "rule"
            }
            .into(),
            ..ItemStat::default()
        });
        entry.missed += 1;
        entry.last_seen = entry.last_seen.max(row.at);
    }
    true
}

/// Finishes the figures: use rates, newest first by deliveries.
pub fn finish_stats(stats: std::collections::BTreeMap<String, ItemStat>) -> Vec<ItemStat> {
    let mut out: Vec<ItemStat> = stats
        .into_values()
        .map(|mut s| {
            s.use_rate = (s.scored > 0).then(|| round3(s.used as f64 / s.scored as f64));
            s
        })
        .collect();
    out.sort_by(|a, b| {
        (b.delivered_body + b.delivered_pointer + b.missed)
            .cmp(&(a.delivered_body + a.delivered_pointer + a.missed))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// The rule and skill verdicts kept for `ids`, with their rows.
async fn stored_items(pool: &SqlitePool, ids: &[i64]) -> HashMap<i64, (QualityRow, PolicyUse)> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(400) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT call_id, row_json, items_json FROM preflight_quality_score \
             WHERE version = ? AND items_json IS NOT NULL AND call_id IN ({marks})"
        );
        let mut query = sqlx::query_as::<_, (i64, String, String)>(sqlx::AssertSqlSafe(sql))
            .bind(SCORE_VERSION);
        for id in chunk {
            query = query.bind(id);
        }
        let Ok(found) = query.fetch_all(pool).await else {
            return HashMap::new();
        };
        for (id, row, items) in found {
            if let (Ok(row), Ok(items)) = (
                serde_json::from_str::<QualityRow>(&row),
                serde_json::from_str::<PolicyUse>(&items),
            ) {
                out.insert(id, (row, items));
            }
        }
    }
    out
}

/// How each rule and skill fared in the preflight calls of `project` between
/// `since` and `until` (the newest `cap` calls): sent with its body or by
/// name, used, opened, missed, characters. One `agent` only when given.
/// Settled calls come from the score table; the rest are scored now.
pub async fn item_stats_in(
    pool: &SqlitePool,
    project: &str,
    since: i64,
    until: Option<i64>,
    agent: Option<&str>,
    cap: i64,
) -> Result<ItemStats, String> {
    let cap = cap.clamp(1, 20_000);
    let ids: Vec<(i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT c.id, c.created_at FROM mcp_call_log c WHERE {PREFLIGHT_WHERE}
           AND (?4 IS NULL OR c.created_at < ?4)
         ORDER BY c.id DESC LIMIT ?5"
    )))
    .bind(project)
    .bind(since)
    .bind(Option::<i64>::None)
    .bind(until)
    .bind(cap + 1)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let capped = ids.len() as i64 > cap;
    let ids: Vec<i64> = ids
        .into_iter()
        .take(cap as usize)
        .map(|(id, _)| id)
        .collect();
    let mut have = stored_items(pool, &ids).await;
    let fresh_ids: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| !have.contains_key(id))
        .collect();
    let manifest = has_manifest_column(pool).await;
    let mut fresh: Vec<PreflightRow> = Vec::with_capacity(fresh_ids.len());
    for chunk in fresh_ids.chunks(400) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "{} WHERE c.id IN ({marks}) ORDER BY c.id DESC",
            preflight_select(manifest)
        );
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for id in chunk {
            query = query.bind(id);
        }
        for row in &query.fetch_all(pool).await.map_err(|e| e.to_string())? {
            fresh.push(preflight_row(row).map_err(|e| e.to_string())?);
        }
    }
    for (row, items) in score_fresh(pool, project, manifest, fresh).await? {
        have.insert(row.id, (row, items));
    }
    let mut stats = ItemStats {
        since,
        until,
        capped,
        ..ItemStats::default()
    };
    let mut per_item = std::collections::BTreeMap::new();
    for id in &ids {
        let Some((row, items)) = have.get(id) else {
            continue;
        };
        if add_to_stats(&mut per_item, row, items, agent) {
            stats.calls += 1;
            if row.quality.observed {
                stats.observed_calls += 1;
            }
            *stats.agents.entry(row.agent.clone()).or_default() += 1;
        }
    }
    stats.items = finish_stats(per_item);
    Ok(stats)
}

/// [`item_stats_in`] on the usage database.
pub async fn item_stats(
    project: &str,
    since: i64,
    until: Option<i64>,
    agent: Option<&str>,
    cap: i64,
) -> Result<ItemStats, String> {
    let pool = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    item_stats_in(&pool, project, since, until, agent, cap).await
}

#[cfg(test)]
mod tests;

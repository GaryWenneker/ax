//! The answer model: a small local model that writes short answers from what ax found.
//!
//! It never replaces the agent in the IDE; it only summarises ax's own data (history,
//! memories, notes) into a clear Markdown answer, and helps preflight pick search terms.
//! Retrieval comes first: ax finds the facts, the model only words them.
//!
//! One code path for `ax answer`, the MCP tool `ax_answer`, AX Admin and preflight. The model
//! is loaded once per process and kept in memory; jobs run on their own thread and stream
//! their text, so a caller can poll (MCP, Admin) or follow along (CLI).
//!
//! Inference is pure Rust (candle, quantized Qwen2 from GGUF) and builds with the
//! `neural-answer` feature. Without it the catalogue, downloads and status still work.

use super::{
    catalog, installed, models_dir, now_ms, spec, write_atomic, ModelKind, ModelSpec, AGENT_NOTE,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(feature = "neural-answer")]
mod engine;
pub mod preflight;
#[cfg(feature = "neural-answer")]
mod qwen2;

/// Whether answer inference is built into this program.
pub fn built() -> bool {
    cfg!(feature = "neural-answer")
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Selection {
    #[serde(default)]
    model: Option<String>,
    #[serde(default = "yes")]
    enabled: bool,
}

fn yes() -> bool {
    true
}

fn selection_path() -> Result<std::path::PathBuf, String> {
    Ok(models_dir()?.join("answer.json"))
}

fn read_selection() -> Option<Selection> {
    let raw = std::fs::read(selection_path().ok()?).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// The answer model in use: the one picked with `use`, else the first installed one
/// (recommended first). `None` when answers are turned off or none is installed.
pub fn selected() -> Option<&'static ModelSpec> {
    let selection = read_selection().unwrap_or(Selection {
        model: None,
        enabled: true,
    });
    if !selection.enabled {
        return None;
    }
    if let Some(id) = selection.model.as_deref() {
        if let Ok(spec) = spec(id) {
            if spec.kind == ModelKind::Generative && installed(spec.id).is_some() {
                return Some(spec);
            }
        }
    }
    let mut generative: Vec<&'static ModelSpec> = catalog()
        .iter()
        .filter(|m| m.kind == ModelKind::Generative)
        .collect();
    generative.sort_by_key(|m| !m.recommended);
    generative.into_iter().find(|m| installed(m.id).is_some())
}

/// The model answers come from in this program: selected and built in.
pub fn available() -> Option<&'static ModelSpec> {
    if built() {
        selected()
    } else {
        None
    }
}

/// Uses an installed answer model for answers.
pub fn use_answer_model(id: &str) -> Result<&'static ModelSpec, String> {
    let spec = spec(id)?;
    if spec.kind != ModelKind::Generative {
        return Err(format!("'{}' is not an answer model", spec.id));
    }
    if installed(spec.id).is_none() {
        return Err(format!(
            "model '{}' is not installed; run `ax model pull {}` first",
            spec.id, spec.id
        ));
    }
    write_selection(&Selection {
        model: Some(spec.id.to_string()),
        enabled: true,
    })?;
    Ok(spec)
}

/// Turns answers off; the model stays on disk.
pub fn turn_off() -> Result<bool, String> {
    let was = selected().is_some();
    write_selection(&Selection {
        model: read_selection().and_then(|s| s.model),
        enabled: false,
    })?;
    #[cfg(feature = "neural-answer")]
    engine::unload();
    Ok(was)
}

fn write_selection(selection: &Selection) -> Result<(), String> {
    write_atomic(
        &selection_path()?,
        &serde_json::to_vec_pretty(selection).map_err(|e| e.to_string())?,
    )
}

/// Whether the model is in memory now (a first answer then starts at once).
pub fn loaded() -> bool {
    #[cfg(feature = "neural-answer")]
    {
        engine::loaded_id().is_some()
    }
    #[cfg(not(feature = "neural-answer"))]
    {
        false
    }
}

/// Loads the answer model in the background, so the first answer or preflight does not wait.
pub fn warm() {
    #[cfg(feature = "neural-answer")]
    if let Some(spec) = available() {
        if engine::loaded_id() != Some(spec.id) {
            std::thread::spawn(move || {
                let _ = engine::ensure_loaded(spec);
            });
        }
    }
}

/// Loads the chosen answer model in this thread. `Ok(false)` when none is chosen.
pub fn load_now() -> Result<bool, String> {
    #[cfg(feature = "neural-answer")]
    if let Some(spec) = available() {
        engine::ensure_loaded(spec)?;
        return Ok(true);
    }
    Ok(false)
}

/// Where the loaded model runs: "metal" (the GPU of a Mac) or "cpu"; None when not loaded.
pub fn device() -> Option<&'static str> {
    #[cfg(feature = "neural-answer")]
    {
        engine::device_name()
    }
    #[cfg(not(feature = "neural-answer"))]
    {
        None
    }
}

pub fn status_json() -> Value {
    let model = selected();
    json!({
        "state": if model.is_some() && built() { "on" } else { "off" },
        "model": model.map(|m| m.id),
        "modelName": model.map(|m| m.name),
        "loaded": loaded(),
        "device": device(),
        "built": built(),
        "note": if built() { Value::Null } else { json!("this ax is built without the answer feature") },
        "agentNote": AGENT_NOTE,
    })
}

// ---------------------------------------------------------------------------------------
// Prompt
// ---------------------------------------------------------------------------------------

/// What the model knows about ax and how it must answer.
pub const SYSTEM_PROMPT: &str = "You are the answer helper inside ax, a local tool that remembers a developer's work. You never replace the developer's coding agent; you only summarise what ax found.

What ax knows:
- History: days with chats (an agent conversation in an IDE), turns (one request and the agent's answer) and git commits.
- Memories: decisions, bug fixes, lessons, conventions and notes the developer or agent stored.
- Project notes and code symbols (functions, files) from ax's code graph.

The facts are in the FOUND block. Use only those facts; do not repeat the question. If they do not answer the question, say so in one sentence.

When an EARLIER IN THIS CHAT block is given, the QUESTION is a follow-up in that conversation: use the earlier turns to understand what it refers to (it, that, the second one), and do not repeat an earlier answer.

When the facts are numbered ([1], [2], ...):
- Write a bullet list, one bullet per piece of work that was done, said as its outcome in the past tense (a verb such as Fixed, Added or Removed, then what in the facts it was about), not as a quote of a chat.
- Merge facts about the same work into one bullet; never write two bullets that say the same.
- Leave out facts that are not about the topic of the question.
- End each bullet with the numbers of its facts, like [1] or [2][5]. Cite only numbers from FOUND.
- Never copy a fact that ends in … ; say what it did in your own words.

When the facts are a period without numbers (History with days, chats, requests and commits):
- The question asks what was done in that period; \"you\" and \"je\" mean the developer and their agents. There was work: never say there was none.
- Write 2 to 4 bullets about the main work of the period, each in your own words and in the past tense. Do not copy a request or a commit subject, and do not count things.
- Example FOUND: 2026-12-11 commit: Ledger: total in integer cents, never floats (#42); 2026-12-11 chat: Round invoice totals to whole cents
- Example answer:
  - Fixed the ledger total by storing amounts as whole cents
  - Made invoice totals round each line the same way

Answer format:
- First line: exactly one emoji as your reaction to the question (for example 👍 🎉 🤔 🔍 ✅), nothing else on that line.
- Then a short Markdown answer: a few bullets or short paragraphs, a heading only when it helps. Keep it under 180 words.
- Put code, JSON or XML in fenced blocks with a language tag (```json, ```xml, ```rust).
- Answer in the language of the question (Dutch or English).";

/// Lines of the system prompt's examples. A small model sometimes copies one as if it were
/// work it found; such a line is taken out of the answer unless the evidence itself says it.
const PROMPT_EXAMPLES: &[&str] = &[
    "fixed the ledger total by storing amounts as whole cents",
    "made invoice totals round each line the same way",
    "stored agent turns in the vault",
];

fn normalized(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The answer without lines that repeat a prompt example the evidence does not hold, and how many went.
fn drop_prompt_examples(answer: &str, evidence: &str) -> (String, usize) {
    let ev = normalized(evidence);
    let examples: Vec<String> = PROMPT_EXAMPLES
        .iter()
        .map(|e| normalized(e))
        .filter(|e| !ev.contains(e.as_str()))
        .collect();
    let mut dropped = 0;
    let kept: Vec<&str> = answer
        .lines()
        .filter(|line| {
            let n = normalized(line);
            let copied = examples.iter().any(|e| n.contains(e.as_str()));
            if copied {
                dropped += 1;
            }
            !copied
        })
        .collect();
    (kept.join("\n"), dropped)
}

/// Words at the start of a line that, said twice, mean the model is looping: a second
/// line that opens with the same words as an earlier one is a repeat, not new work.
const REPEAT_WORDS: usize = 7;

/// The words of a line without its bullet, citations and punctuation, lower case.
fn line_words(line: &str) -> Vec<String> {
    let mut l = line.trim();
    for marker in ["- ", "* ", "• "] {
        l = l.strip_prefix(marker).unwrap_or(l);
    }
    normalized(l)
        .split_whitespace()
        .filter(|w| !w.chars().all(|c| c.is_ascii_digit()) || w.len() > 2)
        .map(str::to_string)
        .collect()
}

/// The key a line is compared by: its first words, or the whole line when it is short.
fn repeat_key(words: &[String]) -> Option<String> {
    (words.len() >= 3).then(|| words[..words.len().min(REPEAT_WORDS)].join(" "))
}

/// Whether the last line of `text` (still being written or not) repeats an earlier line:
/// the same opening words, or the same whole line. The engine stops there.
pub fn repeats_earlier_line(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let Some((last, earlier)) = lines.split_last() else {
        return false;
    };
    let words = line_words(last);
    // A line still being written is judged once it has its opening words.
    if words.len() < REPEAT_WORDS && !text.ends_with('\n') {
        return false;
    }
    let Some(key) = repeat_key(&words) else {
        return false;
    };
    earlier
        .iter()
        .filter_map(|l| repeat_key(&line_words(l)))
        .any(|k| k == key || (k.starts_with(&key) && words.len() < REPEAT_WORDS))
}

/// The answer with each repeated line (see [`repeats_earlier_line`]) left out, and how many went.
pub fn drop_repeated_lines(answer: &str) -> (String, usize) {
    let mut seen: Vec<(String, Vec<String>)> = Vec::new();
    let mut dropped = 0;
    let lines: Vec<&str> = answer.lines().collect();
    let open_end = !answer.ends_with('\n');
    let mut kept: Vec<&str> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let words = line_words(line);
        let Some(key) = repeat_key(&words) else {
            kept.push(line);
            continue;
        };
        // The last line, still unfinished, that so far says what an earlier line said.
        let unfinished_repeat = open_end
            && i + 1 == lines.len()
            && seen.iter().any(|(_, earlier)| {
                words.len() <= earlier.len()
                    && words[..words.len() - 1] == earlier[..words.len() - 1]
                    && earlier[words.len() - 1].starts_with(&words[words.len() - 1])
            });
        if unfinished_repeat || seen.iter().any(|(k, _)| *k == key) {
            dropped += 1;
            continue;
        }
        seen.push((key, words));
        kept.push(line);
    }
    (kept.join("\n"), dropped)
}

/// What the model does for preflight: turn a prompt into search terms, both languages.
pub const TERMS_PROMPT: &str = "You help ax, a local tool that remembers a developer's work, search its memories and history. Given a developer's prompt, write one line of 3 to 8 short search terms: the key topics, file or code names, and their translation (Dutch to English or English to Dutch). Comma separated, lower case, nothing else.

Example prompt: Waarom faalt de login test sinds gisteren?
Example line: login, test, failing, falen, authentication, inloggen";

/// The reactions an answer starts with; the model picks one.
pub const REACTIONS: &[&str] = &["👍", "🎉", "🤔", "🔍", "✅", "💡", "👀", "📝", "🙂", "⚠️"];

/// The system prompts the engine computes when it loads, so first calls are quick.
pub const KNOWN_SYSTEM_PROMPTS: &[&str] = &[SYSTEM_PROMPT, TERMS_PROMPT];

/// The longest context the model reads, in characters: about 1000 tokens, so the first
/// word comes quickly on a laptop.
pub const CONTEXT_CAP: usize = 3_600;

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn day_of(ms: i64) -> String {
    // UTC date; good enough to order and name days in a short context.
    let days = ms.div_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 to (year, month, day). Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Lines from an `ax_history` JSON answer (overview by day, or a search).
/// The days of a period overview. `ax_history` in JSON gives a period as flat `chats` and
/// `commits` (no `days`): they are grouped per local day here, so the model sees them.
fn period_days(history: &Value) -> Vec<Value> {
    if let Some(days) = history.get("days").and_then(Value::as_array) {
        return days.clone();
    }
    let chats = history.get("chats").and_then(Value::as_array);
    let commits = history.get("commits").and_then(Value::as_array);
    if chats.is_none() && commits.is_none() {
        return Vec::new();
    }
    let mut days: std::collections::BTreeMap<String, (Vec<Value>, Vec<Value>, u64)> =
        Default::default();
    for chat in chats.into_iter().flatten() {
        let turns = chat.get("turns").and_then(Value::as_array);
        let last = turns
            .into_iter()
            .flatten()
            .filter_map(|t| t.get("atMs").and_then(Value::as_i64))
            .max()
            .unwrap_or(0);
        let entry = days.entry(day_of(last)).or_default();
        entry.2 += turns.map_or(0, Vec::len) as u64;
        entry.0.push(chat.clone());
    }
    for commit in commits.into_iter().flatten() {
        let at = commit.get("atMs").and_then(Value::as_i64).unwrap_or(0);
        days.entry(day_of(at)).or_default().1.push(commit.clone());
    }
    days.into_iter()
        .rev()
        .map(|(day, (chats, commits, requests))| json!({"day": day, "chats": chats, "commits": commits, "requests": requests}))
        .collect()
}

fn history_lines(history: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for day in period_days(history) {
        let day = &day;
        out.push(format!(
            "Day {} ({} requests)",
            text(day, "day"),
            day.get("requests").and_then(Value::as_u64).unwrap_or(0)
        ));
        for chat in day
            .get("chats")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let turns = chat.get("turns").and_then(Value::as_array);
            let title = Some(text(chat, "title"))
                .filter(|t| !t.is_empty())
                .or_else(|| {
                    turns
                        .and_then(|t| t.last())
                        .map(|t| text(t, "request"))
                        .filter(|t| !t.is_empty())
                })
                .unwrap_or_else(|| text(chat, "session"));
            out.push(format!(
                "- chat \"{}\" ({} turns)",
                clip(&title, 80),
                turns.map_or(0, Vec::len)
            ));
            // Compact: the last two requests, short, and not the title said again.
            let said = normalized(&title);
            for turn in turns.into_iter().flatten().rev().take(2) {
                let request = text(turn, "request");
                let n = normalized(&request);
                if !request.is_empty() && !said.starts_with(&n) && !n.starts_with(&said) {
                    out.push(format!("  - asked: {}", clip(&request, 90)));
                }
            }
        }
        for commit in day
            .get("commits")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            out.push(format!("- commit: {}", clip(&text(commit, "subject"), 110)));
        }
    }
    for entry in history
        .get("entries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let at = entry.get("atMs").and_then(Value::as_i64).unwrap_or(0);
        let outcome = text(entry, "outcome");
        out.push(format!(
            "- {} {} \"{}\"{}",
            day_of(at),
            text(entry, "kind"),
            clip(&text(entry, "title"), 100),
            if outcome.is_empty() {
                String::new()
            } else {
                format!(": {}", clip(&outcome, 120))
            }
        ));
    }
    for chat in history
        .get("chats")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        // Search hits in chats (the overview's chats sit under days).
        if chat.get("snippet").is_some() {
            let at = chat.get("atMs").and_then(Value::as_i64).unwrap_or(0);
            out.push(format!(
                "- {} chat: {}",
                day_of(at),
                clip(&text(chat, "snippet"), 140)
            ));
        }
    }
    out
}

/// Lines from an `ax_recall` answer.
fn memory_lines(memories: &Value) -> Vec<String> {
    let list = memories
        .get("matches")
        .or_else(|| memories.get("memories"))
        .and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .map(|m| {
            let title = Some(text(m, "title"))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| text(m, "id"));
            let body = Some(text(m, "excerpt"))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| text(m, "body"));
            let kind = text(m, "kind");
            format!(
                "- {} \"{}\"{}",
                if kind.is_empty() {
                    "memory".into()
                } else {
                    kind
                },
                clip(&title, 100),
                if body.is_empty() || body == title {
                    String::new()
                } else {
                    format!(": {}", clip(&body, 160))
                }
            )
        })
        .collect()
}

/// Numbered facts AX Admin already gathered, deduplicated and ranked
/// (`history.evidence`: `[{n, kind, date, title, outcome}]`). The model cites them as `[n]`.
fn evidence_lines(history: &Value) -> Option<Vec<String>> {
    let list = history.get("evidence")?.as_array()?;
    let mut out = Vec::new();
    if let Some(topic) = history.get("topic").and_then(Value::as_str) {
        if !topic.trim().is_empty() {
            out.push(format!("Topic: {}", topic.trim()));
        }
    }
    for item in list {
        let n = item.get("n").and_then(Value::as_u64).unwrap_or(0);
        if n == 0 {
            continue;
        }
        let outcome = text(item, "outcome");
        let title = text(item, "title");
        out.push(format!(
            "[{n}] {} {}: {}{}",
            text(item, "date"),
            text(item, "kind"),
            clip(&title, 140),
            if outcome.is_empty() || outcome == title {
                String::new()
            } else {
                format!(" -> {}", clip(&outcome, 200))
            }
        ));
    }
    Some(out)
}

/// The FOUND block: memories first (they are short and dense), then history, capped at
/// `cap` characters on whole lines. Returns the block and whether lines were left out.
/// Numbered evidence from AX Admin (`history.evidence`) replaces both.
pub fn build_context(
    history: Option<&Value>,
    memories: Option<&Value>,
    cap: usize,
) -> (String, bool) {
    let mut lines = Vec::new();
    if let Some(evidence) = history.and_then(evidence_lines) {
        let mut out = String::new();
        let mut cut = false;
        for line in evidence {
            if out.len() + line.len() + 1 > cap {
                cut = true;
                break;
            }
            out.push_str(&line);
            out.push('\n');
        }
        if out.is_empty() {
            out.push_str("(nothing found)\n");
        }
        return (out, cut);
    }
    let mem = memories.map(memory_lines).unwrap_or_default();
    if !mem.is_empty() {
        lines.push("Memories:".to_string());
        lines.extend(mem);
    }
    let hist = history.map(history_lines).unwrap_or_default();
    if !hist.is_empty() {
        lines.push("History:".to_string());
        lines.extend(hist);
    }
    let mut out = String::new();
    let mut cut = false;
    for line in lines {
        if out.len() + line.len() + 1 > cap {
            cut = true;
            break;
        }
        out.push_str(&line);
        out.push('\n');
    }
    if out.is_empty() {
        out.push_str("(nothing found)\n");
    }
    (out, cut)
}

/// A system block in Qwen's chat format. The engine computes it once and keeps it.
pub fn system_block(system: &str) -> String {
    format!("<|im_start|>system\n{system}<|im_end|>\n")
}

/// A user turn and the start of the model's answer.
pub fn user_block(user: &str) -> String {
    format!("<|im_start|>user\n{user}<|im_end|>\n<|im_start|>assistant\n")
}

/// Dutch or English, by counting common words (the answer follows the question).
pub fn is_dutch(text: &str) -> bool {
    const NL: &[&str] = &[
        "wat",
        "wie",
        "wanneer",
        "waarom",
        "hoe",
        "welke",
        "waar",
        "heb",
        "hebben",
        "ik",
        "je",
        "jij",
        "we",
        "wij",
        "de",
        "het",
        "een",
        "er",
        "is",
        "zijn",
        "gedaan",
        "gemaakt",
        "gisteren",
        "vandaag",
        "vorige",
        "deze",
        "afgelopen",
        "week",
        "maand",
        "over",
        "aan",
        "mijn",
        "onze",
        "afspraak",
        "niet",
        "ook",
        "van",
        "voor",
        "met",
    ];
    const EN: &[&str] = &[
        "what",
        "who",
        "when",
        "why",
        "how",
        "which",
        "where",
        "did",
        "do",
        "does",
        "have",
        "has",
        "i",
        "you",
        "we",
        "the",
        "a",
        "an",
        "is",
        "are",
        "was",
        "were",
        "done",
        "made",
        "yesterday",
        "today",
        "last",
        "this",
        "past",
        "week",
        "month",
        "about",
        "on",
        "my",
        "our",
        "rule",
        "not",
        "also",
        "of",
        "for",
        "with",
    ];
    let mut nl = 0;
    let mut en = 0;
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
    {
        nl += usize::from(NL.contains(&word.as_str()));
        en += usize::from(EN.contains(&word.as_str()));
    }
    nl > en
}

/// The user turn of an answer: the facts, the question and the language to answer in.
pub fn answer_user_turn(question: &str, context: &str) -> String {
    let lang = if is_dutch(question) {
        "Dutch"
    } else {
        "English"
    };
    format!(
        "FOUND:\n{context}\nQUESTION: {}\n\n(Reply in {lang}. Start with one emoji on its own line.)",
        question.trim()
    )
}

/// How many earlier messages of a chat go with a follow-up, and how long each may be.
pub const CONVERSATION_TURNS: usize = 6;
pub const CONVERSATION_CHARS: usize = 600;
/// How long an earlier answer of ax may be in that block.
pub const ASSISTANT_TURN_CHARS: usize = 240;

/// The earlier turns of a chat (`[{role: user|assistant, text}]`, oldest first) as the
/// EARLIER IN THIS CHAT block: the last [`CONVERSATION_TURNS`], each clipped. Empty when
/// there are none.
pub fn conversation_block(conversation: Option<&Value>) -> String {
    let Some(turns) = conversation.and_then(Value::as_array) else {
        return String::new();
    };
    let lines: Vec<String> = turns
        .iter()
        .filter_map(|t| {
            let assistant = text(t, "role") == "assistant";
            // ax's own earlier answers stay short: a small model copies a long one line by
            // line instead of answering the follow-up.
            let cap = if assistant {
                ASSISTANT_TURN_CHARS
            } else {
                CONVERSATION_CHARS
            };
            let said = clip(text(t, "text").trim(), cap);
            if said.is_empty() {
                return None;
            }
            let who = if assistant { "ax" } else { "Developer" };
            Some(format!("{who}: {}", said.replace('\n', " ")))
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let start = lines.len().saturating_sub(CONVERSATION_TURNS);
    format!("EARLIER IN THIS CHAT:\n{}\n\n", lines[start..].join("\n"))
}

/// The whole prompt in Qwen's chat format.
pub fn build_prompt(question: &str, context: &str) -> String {
    format!(
        "{}{}",
        system_block(SYSTEM_PROMPT),
        user_block(&answer_user_turn(question, context))
    )
}

/// Splits the model's first line off when it is a reaction (one short emoji line).
/// Returns (reaction, rest). While the first line is still being written, nothing is
/// shown yet (`None`, "").
pub fn split_reaction(text: &str) -> (Option<String>, String) {
    let trimmed = text.trim_start();
    let Some((first, rest)) = trimmed.split_once('\n') else {
        // Still on the first line: hold it back while it looks like an emoji.
        if trimmed.chars().count() <= 3 && !trimmed.chars().any(|c| c.is_alphanumeric()) {
            return (None, String::new());
        }
        return (None, trimmed.to_string());
    };
    let first = first.trim();
    let looks_like_emoji = !first.is_empty()
        && first.chars().count() <= 4
        && !first
            .chars()
            .any(|c| c.is_alphanumeric() || c.is_ascii_punctuation());
    if looks_like_emoji {
        (Some(first.to_string()), rest.trim_start().to_string())
    } else {
        (None, trimmed.to_string())
    }
}

// ---------------------------------------------------------------------------------------
// Jobs
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobKind {
    Answer,
    Preflight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Running,
    Done,
    Cancelled,
    Failed,
}

#[derive(Debug)]
struct Job {
    kind: JobKind,
    /// The question or prompt, short, for lists.
    prompt: String,
    /// The chat session a preflight job belongs to.
    session: Option<String>,
    text: String,
    tokens: usize,
    state: JobState,
    error: Option<String>,
    started_ms: i64,
    finished_ms: Option<i64>,
    /// First token time, for tokens per second.
    first_token_ms: Option<i64>,
    cancel: Arc<AtomicBool>,
    /// The user chose to wait (AX Admin or the agent); informational.
    waiting: bool,
    /// Extra data the caller keeps with the job (preflight keeps its prompt here).
    data: Value,
}

static JOBS: Mutex<Option<HashMap<String, Job>>> = Mutex::new(None);

fn with_jobs<T>(f: impl FnOnce(&mut HashMap<String, Job>) -> T) -> T {
    let mut guard = JOBS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

/// Finished jobs are kept this long so a late poll still gets the answer.
const KEEP_MS: i64 = 15 * 60 * 1000;

fn prune(jobs: &mut HashMap<String, Job>) {
    let now = now_ms();
    jobs.retain(|_, j| j.finished_ms.is_none_or(|f| now - f < KEEP_MS));
}

fn new_id(kind: JobKind) -> String {
    let prefix = match kind {
        JobKind::Answer => "ans_",
        JobKind::Preflight => "mj_",
    };
    format!(
        "{prefix}{}",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    )
}

/// What a job has so far.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub job: String,
    pub kind: JobKind,
    pub prompt: String,
    pub session: Option<String>,
    /// The raw text the model wrote so far.
    pub raw: String,
    pub state: JobState,
    pub done: bool,
    pub error: Option<String>,
    pub tokens: usize,
    pub elapsed_ms: i64,
    pub tokens_per_sec: Option<f64>,
    pub waiting: bool,
    pub data: Value,
}

impl JobView {
    /// The answer as the Admin and `ax_answer` show it: reaction apart, text without it.
    pub fn answer_json(&self) -> Value {
        let (reaction, text) = split_reaction(&self.raw);
        // A small model can loop on one sentence: a line said again goes before the check.
        let (text, repeated) = drop_repeated_lines(&text);
        // An answer is checked against its evidence: what the evidence does not hold is
        // never shown (see `grounded`).
        let mut dropped = repeated;
        let text = match (self.kind, self.data.get("evidence").and_then(Value::as_str)) {
            (JobKind::Answer, Some(evidence)) => {
                let question = self
                    .data
                    .get("question")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let checked =
                    super::grounded::check_answer(&text, evidence, question, is_dutch(question));
                // A line copied from the prompt's own examples is never work that was done.
                let (kept, copied) = drop_prompt_examples(&checked.text, evidence);
                dropped += checked.dropped + copied;
                if (checked.empty || (copied > 0 && kept.trim().is_empty())) && !self.done {
                    String::new()
                } else {
                    kept
                }
            }
            _ => text,
        };
        let by = match self.kind {
            JobKind::Answer => self
                .data
                .get("by")
                .and_then(Value::as_str)
                .unwrap_or(BY_LOCAL)
                .to_string(),
            JobKind::Preflight => BY_LOCAL.to_string(),
        };
        json!({
            "job": self.job,
            "by": by,
            "backend": self.data.get("backend").cloned().unwrap_or(json!("local")),
            "cliError": self.data.get("cliError").cloned().unwrap_or(Value::Null),
            "dropped": dropped,
            "text": text,
            "reaction": reaction,
            "done": self.done,
            "state": self.state,
            "error": self.error,
            "tokens": self.tokens,
            "elapsedMs": self.elapsed_ms,
            "tokensPerSec": self.tokens_per_sec,
        })
    }
}

fn view(id: &str, j: &Job) -> JobView {
    let now = now_ms();
    let end = j.finished_ms.unwrap_or(now);
    let tps = j.first_token_ms.and_then(|first| {
        let secs = (end - first) as f64 / 1000.0;
        (secs > 0.05 && j.tokens > 1).then(|| ((j.tokens - 1) as f64 / secs * 10.0).round() / 10.0)
    });
    JobView {
        job: id.to_string(),
        kind: j.kind,
        prompt: j.prompt.clone(),
        session: j.session.clone(),
        raw: j.text.clone(),
        state: j.state,
        done: j.state != JobState::Running,
        error: j.error.clone(),
        tokens: j.tokens,
        elapsed_ms: end - j.started_ms,
        tokens_per_sec: tps,
        waiting: j.waiting,
        data: j.data.clone(),
    }
}

pub fn job(id: &str) -> Option<JobView> {
    with_jobs(|jobs| jobs.get(id).map(|j| view(id, j)))
}

pub fn jobs() -> Vec<JobView> {
    with_jobs(|jobs| {
        prune(jobs);
        let mut out: Vec<JobView> = jobs.iter().map(|(id, j)| view(id, j)).collect();
        out.sort_by_key(|v| -v.elapsed_ms);
        out
    })
}

/// Stops a job. Returns false when it was not running.
pub fn cancel(id: &str) -> bool {
    with_jobs(|jobs| match jobs.get_mut(id) {
        Some(j) if j.state == JobState::Running => {
            j.cancel.store(true, Ordering::SeqCst);
            j.state = JobState::Cancelled;
            j.finished_ms = Some(now_ms());
            true
        }
        _ => false,
    })
}

/// Marks that the user chose to wait for a job.
pub fn mark_waiting(id: &str) -> bool {
    with_jobs(|jobs| match jobs.get_mut(id) {
        Some(j) => {
            j.waiting = true;
            true
        }
        None => false,
    })
}

/// Cancels running preflight jobs of a session (a new prompt there makes them stale).
pub fn cancel_session_preflight(session: &str) -> Vec<String> {
    let ids: Vec<String> = with_jobs(|jobs| {
        jobs.iter()
            .filter(|(_, j)| {
                j.kind == JobKind::Preflight
                    && j.state == JobState::Running
                    && j.session.as_deref() == Some(session)
            })
            .map(|(id, _)| id.clone())
            .collect()
    });
    for id in &ids {
        cancel(id);
    }
    ids
}

/// What a job's runner calls with each piece of text.
pub struct JobSink {
    id: String,
    cancel: Arc<AtomicBool>,
}

impl JobSink {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    pub fn push(&self, piece: &str) {
        with_jobs(|jobs| {
            if let Some(j) = jobs.get_mut(&self.id) {
                if j.first_token_ms.is_none() {
                    j.first_token_ms = Some(now_ms());
                }
                j.text.push_str(piece);
                j.tokens += 1;
            }
        });
    }
    pub fn finish(&self, result: Result<(), String>) {
        with_jobs(|jobs| {
            if let Some(j) = jobs.get_mut(&self.id) {
                if j.state == JobState::Running {
                    j.state = match result {
                        Ok(()) => JobState::Done,
                        Err(e) => {
                            j.error = Some(e);
                            JobState::Failed
                        }
                    };
                    j.finished_ms = Some(now_ms());
                }
            }
        });
    }
}

/// Registers a job and returns its id with the sink its runner writes to. The caller runs
/// the work (see [`start_generation`]); tests drive the sink by hand.
pub fn register_job(
    kind: JobKind,
    prompt: &str,
    session: Option<&str>,
    data: Value,
) -> (String, JobSink) {
    let id = new_id(kind);
    let cancel = Arc::new(AtomicBool::new(false));
    with_jobs(|jobs| {
        prune(jobs);
        jobs.insert(
            id.clone(),
            Job {
                kind,
                prompt: clip(prompt.trim(), 200),
                session: session.map(str::to_string),
                text: String::new(),
                tokens: 0,
                state: JobState::Running,
                error: None,
                started_ms: now_ms(),
                finished_ms: None,
                first_token_ms: None,
                cancel: cancel.clone(),
                waiting: false,
                data,
            },
        );
    });
    (id.clone(), JobSink { id, cancel })
}

/// Starts writing an answer to `chat_prompt` on its own thread. Errors when no answer
/// model is available.
pub fn start_generation(
    kind: JobKind,
    label: &str,
    session: Option<&str>,
    system: &'static str,
    user: String,
    max_tokens: usize,
    data: Value,
) -> Result<String, String> {
    // An answer over evidence may come from a vendor CLI chosen on this machine
    // (`cli_backend`); search terms and preflight stay on the local model.
    if kind == JobKind::Answer && data.get("evidence").is_some() {
        if let Some(vendor) = super::cli_backend::chosen() {
            return Ok(start_cli_generation(
                vendor, label, system, user, max_tokens, data,
            ));
        }
    }
    let spec = available().ok_or_else(|| "no answer model is installed and on".to_string())?;
    let (id, sink) = register_job(kind, label, session, data);
    #[cfg(feature = "neural-answer")]
    {
        std::thread::Builder::new()
            .name(format!("ax-answer-{id}"))
            .spawn(move || {
                let result = engine::generate(spec, system, &user, max_tokens, &sink);
                sink.finish(result);
            })
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(feature = "neural-answer"))]
    {
        let _ = (spec, system, user, max_tokens);
        sink.finish(Err("this ax is built without the answer feature".into()));
    }
    Ok(id)
}

/// Who wrote a job's answer, as the UI says it after "by".
pub const BY_LOCAL: &str = "ax's local model";

/// Whether an answer can be written here: a local model, or a vendor CLI chosen.
pub fn can_answer() -> bool {
    available().is_some() || super::cli_backend::chosen().is_some()
}

impl JobSink {
    /// Sets one key of the job's data (who answered, why a CLI failed).
    pub fn set_data(&self, key: &str, value: Value) {
        with_jobs(|jobs| {
            if let Some(j) = jobs.get_mut(&self.id) {
                if !j.data.is_object() {
                    j.data = json!({});
                }
                j.data[key] = value;
            }
        });
    }
}

/// An answer worded by a vendor CLI; on failure the local model writes it, and without
/// one the job fails so the caller shows ax's own answer.
fn start_cli_generation(
    vendor: super::cli_backend::Vendor,
    label: &str,
    system: &'static str,
    user: String,
    max_tokens: usize,
    mut data: Value,
) -> String {
    if data.is_object() {
        data["by"] = json!(vendor.label());
        data["backend"] = json!(vendor.id());
    }
    let (id, sink) = register_job(JobKind::Answer, label, None, data);
    let spawned = std::thread::Builder::new()
        .name(format!("ax-answer-cli-{id}"))
        .spawn(move || {
            let result = super::cli_backend::generate(
                vendor,
                system,
                &user,
                super::cli_backend::ANSWER_TIMEOUT,
                &sink.cancel,
            );
            match result {
                Ok(text) => {
                    // The same cap as the local model: about 4 characters a token, cut at a line.
                    let text = super::cli_backend::clip_lines(&text, max_tokens * 4);
                    sink.push(&text);
                    sink.finish(Ok(()));
                }
                Err(_) if sink.cancelled() => sink.finish(Ok(())),
                Err(e) => {
                    sink.set_data("cliError", json!(e));
                    match available() {
                        Some(spec) => {
                            sink.set_data("by", json!(BY_LOCAL));
                            sink.set_data("backend", json!("local"));
                            #[cfg(feature = "neural-answer")]
                            {
                                let result =
                                    engine::generate(spec, system, &user, max_tokens, &sink);
                                sink.finish(result);
                            }
                            #[cfg(not(feature = "neural-answer"))]
                            {
                                let _ = (spec, max_tokens);
                                sink.finish(Err(e));
                            }
                        }
                        None => {
                            let _ = max_tokens;
                            sink.finish(Err(e));
                        }
                    }
                }
            }
        });
    if let Err(e) = spawned {
        with_jobs(|jobs| {
            if let Some(j) = jobs.get_mut(&id) {
                j.state = JobState::Failed;
                j.error = Some(e.to_string());
                j.finished_ms = Some(now_ms());
            }
        });
    }
    id
}

/// The user turn of an answer (chat format): the earlier turns of the chat, if any, then
/// the facts and the question.
pub fn answer_request(
    question: &str,
    history: Option<&Value>,
    memories: Option<&Value>,
    conversation: Option<&Value>,
) -> String {
    let (context, _) = build_context(history, memories, context_cap(history));
    let earlier = conversation_block(conversation);
    // The facts first, then the chat so far: a follow-up over the same facts starts with
    // the same tokens, so the engine reuses what it computed for them.
    let mut turn = answer_user_turn(question, &context);
    if let Some(at) = turn.rfind("\nQUESTION: ").filter(|_| !earlier.is_empty()) {
        turn.insert_str(at + 1, &earlier);
    }
    if is_period(history) {
        turn.push_str(PERIOD_NOTE);
    }
    user_block(&turn)
}

/// Characters of facts the model reads: fewer for a period, whose work ax shows itself.
pub fn context_cap(history: Option<&Value>) -> usize {
    if is_period(history) {
        PERIOD_CONTEXT_CAP
    } else {
        CONTEXT_CAP
    }
}

/// The longest context of a period's summary, in characters (about 700 tokens).
pub const PERIOD_CONTEXT_CAP: usize = 2_400;

/// Tokens an answer may have; a period's summary is shorter (ax lists the work itself).
pub const ANSWER_MAX_TOKENS: usize = 400;
pub const PERIOD_MAX_TOKENS: usize = 140;
const PERIOD_NOTE: &str = "\n(ax already lists every chat and commit; write at most 4 short bullets, each a different piece of work.)";

/// Whether the history is a period's overview (its days, or its flat chats and commits)
/// rather than a search.
fn is_period(history: Option<&Value>) -> bool {
    history.is_some_and(|h| {
        h.get("evidence").is_none()
            && h.get("kind").and_then(Value::as_str) != Some("search")
            && h.get("entries").is_none()
            && !period_days(h).is_empty()
    })
}

/// Starts an answer to a question over what ax found.
/// `conversation` holds the earlier turns of the chat it is a follow-up in.
pub fn start_answer(
    question: &str,
    history: Option<&Value>,
    memories: Option<&Value>,
    conversation: Option<&Value>,
) -> Result<String, String> {
    let (context, _) = build_context(history, memories, context_cap(history));
    // ax shows a period's work itself; the model only adds a short summary on top.
    let max_tokens = if is_period(history) {
        PERIOD_MAX_TOKENS
    } else {
        ANSWER_MAX_TOKENS
    };
    start_generation(
        JobKind::Answer,
        question,
        None,
        SYSTEM_PROMPT,
        answer_request(question, history, memories, conversation),
        max_tokens,
        // The evidence goes with the job: every poll checks the answer against it.
        json!({ "evidence": context, "question": question }),
    )
}

/// Runs a prompt to the end on this thread (CLI, preflight helpers), calling `on_text`
/// with each piece. Stops early when `stop` turns true.
pub fn generate_blocking(
    system: &'static str,
    user: &str,
    max_tokens: usize,
    on_text: &mut dyn FnMut(&str),
    stop: &AtomicBool,
) -> Result<(), String> {
    let spec = available().ok_or_else(|| "no answer model is installed and on".to_string())?;
    #[cfg(feature = "neural-answer")]
    {
        engine::generate_with(spec, system, user, max_tokens, on_text, stop)
    }
    #[cfg(not(feature = "neural-answer"))]
    {
        let _ = (spec, system, user, max_tokens, on_text, stop);
        Err("this ax is built without the answer feature".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_puts_memories_first_and_respects_the_cap() {
        let history = json!({
            "kind": "overview",
            "days": [{
                "day": "2026-12-11", "requests": 4,
                "chats": [{"title": "History page", "session": "s1",
                    "turns": [{"request": "make one search box", "atMs": 1}]}],
                "commits": [{"subject": "History: one search box", "atMs": 2}]
            }]
        });
        let memories = json!({"matches": [
            {"id": "m1", "kind": "decision", "title": "Use one batch PR", "excerpt": "No PR per feature."}
        ]});
        let (ctx, cut) = build_context(Some(&history), Some(&memories), 10_000);
        assert!(!cut);
        let mem_at = ctx.find("Use one batch PR").unwrap();
        let hist_at = ctx.find("History page").unwrap();
        assert!(mem_at < hist_at, "{ctx}");
        assert!(ctx.contains("commit: History: one search box"));
        assert!(ctx.contains("asked: make one search box"));
        assert!(ctx.contains("decision \"Use one batch PR\": No PR per feature."));

        let (small, cut) = build_context(Some(&history), Some(&memories), 60);
        assert!(cut);
        assert!(small.len() <= 60, "{small}");
        let (empty, _) = build_context(None, None, 100);
        assert_eq!(empty, "(nothing found)\n");
    }

    #[test]
    fn context_reads_search_answers_and_odd_shapes() {
        let history = json!({"kind": "search",
            "entries": [{"atMs": 1_765_000_000_000i64, "kind": "turn", "title": "fix login", "outcome": "done"}],
            "chats": [{"atMs": 1_765_000_000_000i64, "snippet": "we talked about login"}]});
        let (ctx, _) = build_context(Some(&history), Some(&json!("not an object")), 1000);
        assert!(ctx.contains("turn \"fix login\": done"));
        assert!(ctx.contains("chat: we talked about login"));
        assert!(ctx.contains("2025-12-06"), "{ctx}");
    }

    #[test]
    fn numbered_evidence_replaces_raw_history() {
        let history = json!({"topic": "memory storage", "evidence": [
            {"n": 1, "kind": "turn", "date": "2026-12-11", "title": "Store turns in the vault", "outcome": "Turns are stored as memories"},
            {"n": 2, "kind": "commit", "date": "2026-12-10", "title": "Vault: keep engrams (#42)", "outcome": ""},
            {"n": 0, "kind": "turn", "title": "skipped"}
        ], "days": [{"day": "2026-12-11", "chats": [{"title": "raw"}]}]});
        let (ctx, cut) = build_context(Some(&history), None, 10_000);
        assert!(!cut);
        assert!(ctx.starts_with("Topic: memory storage\n"), "{ctx}");
        assert!(ctx.contains(
            "[1] 2026-12-11 turn: Store turns in the vault -> Turns are stored as memories"
        ));
        assert!(ctx.contains("[2] 2026-12-10 commit: Vault: keep engrams (#42)\n"));
        assert!(!ctx.contains("skipped") && !ctx.contains("raw"), "{ctx}");
        for needle in [
            "[2][5]",
            "past tense",
            "Merge facts",
            "not about the topic",
            "a period without numbers",
            "Do not copy a request",
            "never say there was none",
        ] {
            assert!(SYSTEM_PROMPT.contains(needle), "{needle}");
        }
    }

    #[test]
    fn a_flat_period_overview_reaches_the_model() {
        let at = 1_796_990_000_000_i64;
        let history = json!({
            "sinceMs": 0, "untilMs": 0,
            "chats": [{"title": "Round invoice totals", "session": "s1", "turns": [{"atMs": at, "request": "fix the cents"}]}],
            "commits": [{"atMs": at, "hash": "27aec47", "subject": "Ledger: never floats (#42)"}]
        });
        let (ctx, _) = build_context(Some(&history), None, 10_000);
        assert!(
            ctx.contains("- chat \"Round invoice totals\" (1 turns)"),
            "{ctx}"
        );
        assert!(
            ctx.contains("- commit: Ledger: never floats (#42)"),
            "{ctx}"
        );
        assert!(
            ctx.contains(&format!("Day {} (1 requests)", day_of(at))),
            "{ctx}"
        );
        assert_ne!(ctx.trim(), "(nothing found)");
    }

    #[test]
    fn prompt_names_ax_data_and_the_answer_format() {
        let p = build_prompt("  Wat deed ik gisteren?  ", "Memories:\n- x\n");
        assert!(p.starts_with("<|im_start|>system\n"));
        assert!(p.ends_with("<|im_start|>assistant\n"));
        assert!(p.contains("QUESTION: Wat deed ik gisteren?\n\n(Reply in Dutch."));
        assert!(build_prompt("What did I do?", "").contains("(Reply in English."));
        assert!(is_dutch("Wat is de afspraak over pull requests?"));
        assert!(!is_dutch("What is our rule for pull requests?"));
        for needle in [
            "History",
            "Memories",
            "commits",
            "exactly one emoji",
            "```json",
            "language of the question",
            "never replace",
        ] {
            assert!(SYSTEM_PROMPT.contains(needle), "{needle}");
        }
    }

    #[test]
    fn earlier_turns_go_with_a_follow_up_bounded() {
        assert_eq!(conversation_block(None), "");
        assert_eq!(conversation_block(Some(&json!("x"))), "");
        assert_eq!(
            conversation_block(Some(&json!([{"role": "user", "text": "  "}]))),
            ""
        );
        let turns: Vec<Value> = (1..=8)
            .map(|i| {
                json!({
                    "role": if i % 2 == 1 { "user" } else { "assistant" },
                    "text": format!("turn {i}\nline"),
                })
            })
            .collect();
        let block = conversation_block(Some(&Value::Array(turns)));
        assert!(
            block.starts_with("EARLIER IN THIS CHAT:\nDeveloper: turn 3 line\nax: turn 4 line\n")
        );
        assert!(block.ends_with("ax: turn 8 line\n\n"));
        assert!(!block.contains("turn 2"));
        let long = json!([{"role": "assistant", "text": "x".repeat(2_000)}]);
        assert!(conversation_block(Some(&long)).len() < CONVERSATION_CHARS + 40);
        assert!(SYSTEM_PROMPT.contains("EARLIER IN THIS CHAT"));
    }

    #[test]
    fn reaction_is_split_off_the_first_line() {
        assert_eq!(
            split_reaction("👍\n## Gisteren\n- a"),
            (Some("👍".into()), "## Gisteren\n- a".into())
        );
        assert_eq!(split_reaction("🔍"), (None, String::new()));
        assert_eq!(
            split_reaction("Hello\nworld"),
            (None, "Hello\nworld".into())
        );
        assert_eq!(
            split_reaction("\n✅\nDone"),
            (Some("✅".into()), "Done".into())
        );
        assert_eq!(split_reaction("Yes"), (None, "Yes".into()));
    }

    #[test]
    fn a_prompt_example_never_survives_grounding() {
        // Evidence that would let the example through the fact check (no names or numbers to
        // miss), and the model copying the prompt's examples word for word.
        let evidence =
            "2026-12-11 chat: Work on the admin\n2026-12-11 commit: Admin: smaller buttons";
        let (id, sink) = register_job(
            JobKind::Answer,
            "q",
            None,
            json!({"evidence": evidence, "question": "what did I do yesterday"}),
        );
        sink.push("👍\n- Stored agent turns in the vault\n- Fixed the ledger total by storing amounts as whole cents\n- Made the admin buttons smaller");
        sink.finish(Ok(()));
        let v = job(&id).unwrap().answer_json();
        let text = v["text"].as_str().unwrap();
        assert!(!text.to_lowercase().contains("vault"), "{text}");
        assert!(!text.to_lowercase().contains("ledger"), "{text}");
        assert!(v["dropped"].as_u64().unwrap() >= 2);
        for example in PROMPT_EXAMPLES {
            assert!(
                !SYSTEM_PROMPT.to_lowercase().contains("stored agent turns"),
                "{example}"
            );
        }
        // When the evidence itself holds the words, the line is real work and stays.
        let (kept, n) = drop_prompt_examples(
            "- Stored agent turns in the vault [1]",
            "[1] commit: Stored agent turns in the vault",
        );
        assert_eq!(
            (kept.as_str(), n),
            ("- Stored agent turns in the vault [1]", 0)
        );
    }

    #[test]
    fn a_looping_answer_stops_and_its_repeats_go() {
        // What the model wrote for "kan je dat groeperen qua functionaliteit?".
        let looped = "- Op vrijdag 11 december werkte je in 5 chats (40 verzoeken), vooral aan \"seeding\"\n- Op vrijdag 11 december werkte je in 5 chats (40 verzoeken), vooral aan \"release\"\n- Op vrijdag 11 december wer";
        let (kept, n) = drop_repeated_lines(looped);
        assert_eq!(kept.lines().count(), 1, "{kept}");
        assert_eq!(n, 2);
        // The engine stops as soon as a second line opens with the same words.
        assert!(repeats_earlier_line("- Op vrijdag 11 december werkte je in 5 chats (40 verzoeken)\n- Op vrijdag 11 december werkte je in 5 chats"));
        assert!(!repeats_earlier_line(
            "- Op vrijdag 11 december werkte je in 5 chats\n- Op vrijdag"
        ));
        // A whole short line said again counts too; different work does not.
        assert!(repeats_earlier_line(
            "- Fixed the build\n- Fixed the build\n"
        ));
        assert!(!repeats_earlier_line(
            "- Fixed the build [1]\n- Fixed the docs [2]\n"
        ));
        assert!(!repeats_earlier_line(
            "👍\n- Added history search [1]\n- Added the project memory page [2]"
        ));
        let (kept, n) = drop_repeated_lines(
            "👍\n- Added history search [1]\n- Added the project memory page [2]",
        );
        assert_eq!((kept.lines().count(), n), (3, 0));
    }

    #[test]
    fn a_follow_up_keeps_the_facts_first_and_earlier_answers_short() {
        let history = json!({"days": [{"day": "2026-12-11", "requests": 3,
            "chats": [{"title": "History page", "session": "s1",
                "turns": [{"request": "History page", "atMs": 1}, {"request": "make one search box", "atMs": 2}]}],
            "commits": [{"subject": "History: one search box", "atMs": 3}]}]});
        let long = "Op vrijdag werkte je in 5 chats. ".repeat(30);
        let earlier = json!([{"role": "user", "text": "wat deed je gisteren"}, {"role": "assistant", "text": long}]);
        let first = answer_request("wat deed je gisteren", Some(&history), None, None);
        let follow = answer_request(
            "kan je dat groeperen?",
            Some(&history),
            None,
            Some(&earlier),
        );
        // The follow-up starts with the same tokens as the first question (its facts), so
        // the engine reuses their KV cache.
        let facts_end = first.find("QUESTION:").unwrap();
        assert_eq!(&follow[..facts_end], &first[..facts_end]);
        assert!(follow.find("EARLIER IN THIS CHAT").unwrap() > facts_end - 1);
        // ax's long earlier answer is clipped; the title is not repeated as a request.
        let ax_line = follow.lines().find(|l| l.starts_with("ax: ")).unwrap();
        assert!(
            ax_line.chars().count() <= ASSISTANT_TURN_CHARS + 4,
            "{ax_line}"
        );
        assert_eq!(first.matches("History page").count(), 1, "{first}");
        // A period gets the short-summary note; a search does not.
        assert!(first.contains("at most 4 short bullets"));
        let search = json!({"kind": "search", "chats": [{"snippet": "x", "atMs": 1}]});
        assert!(!answer_request("q", Some(&search), None, None).contains("at most 4"));
        assert_eq!(context_cap(Some(&history)), PERIOD_CONTEXT_CAP);
        assert_eq!(context_cap(Some(&search)), CONTEXT_CAP);
    }

    #[test]
    fn jobs_stream_finish_and_cancel() {
        let (id, sink) = register_job(JobKind::Answer, "q", None, Value::Null);
        sink.push("🎉\n");
        sink.push("Done.");
        let v = job(&id).unwrap();
        assert!(!v.done);
        assert_eq!(v.answer_json()["reaction"], "🎉");
        assert_eq!(v.answer_json()["text"], "Done.");
        assert_eq!(v.answer_json()["by"], BY_LOCAL);
        sink.set_data("by", json!("Claude CLI"));
        sink.set_data("backend", json!("claude"));
        let v = job(&id).unwrap();
        assert_eq!(v.answer_json()["by"], "Claude CLI");
        assert_eq!(v.answer_json()["backend"], "claude");
        sink.finish(Ok(()));
        assert_eq!(job(&id).unwrap().state, JobState::Done);
        assert!(!cancel(&id), "a finished job is not cancelled");

        let (pf, sink) = register_job(JobKind::Preflight, "p", Some("axs_1"), json!({"x": 1}));
        assert!(mark_waiting(&pf));
        assert_eq!(cancel_session_preflight("axs_other"), Vec::<String>::new());
        assert_eq!(cancel_session_preflight("axs_1"), vec![pf.clone()]);
        assert!(sink.cancelled());
        sink.finish(Ok(()));
        let v = job(&pf).unwrap();
        assert_eq!(
            v.state,
            JobState::Cancelled,
            "finish after cancel keeps cancelled"
        );
        assert!(v.waiting);
        assert!(jobs().iter().any(|j| j.job == pf));
    }

    #[test]
    fn day_names_are_civil_dates() {
        assert_eq!(day_of(0), "1970-01-01");
        assert_eq!(day_of(1_765_497_600_000), "2025-12-12");
    }
}

#[cfg(all(test, feature = "neural-answer"))]
mod period_probe {
    use super::*;

    /// Prints what the answer model writes for a period question and what survives the
    /// grounding check (AX_MODELS_DIR with a model on, HISTORY_JSON an ax_history overview).
    #[test]
    #[ignore]
    fn probe_period_summary() {
        let path = std::env::var("HISTORY_JSON").expect("HISTORY_JSON");
        let history: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let q = std::env::var("Q").unwrap_or("wat deed je gisteren".into());
        let runs: usize = std::env::var("RUNS")
            .ok()
            .and_then(|r| r.parse().ok())
            .unwrap_or(3);
        let (context, _) = build_context(Some(&history), None, CONTEXT_CAP);
        println!(
            "CONTEXT ({} chars):\n{}",
            context.len(),
            context.chars().take(1500).collect::<String>()
        );
        let mut kept = 0;
        for i in 0..runs {
            let mut out = String::new();
            let stop = AtomicBool::new(false);
            generate_blocking(
                SYSTEM_PROMPT,
                &user_block(&answer_user_turn(&q, &context)),
                400,
                &mut |t| out.push_str(t),
                &stop,
            )
            .unwrap();
            let (_, text) = split_reaction(&out);
            let checked = super::super::grounded::check_answer(&text, &context, &q, is_dutch(&q));
            if !checked.empty {
                kept += 1;
            }
            println!(
                "--- run {i}: dropped {} empty {}\n{out}\n=> {}",
                checked.dropped, checked.empty, checked.text
            );
        }
        println!("SURVIVED {kept}/{runs}");
    }
}

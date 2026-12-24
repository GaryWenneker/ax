//! The subject a prompt names, and what the whole turn history holds on it.
//!
//! A new chat that gets a task on something older sessions worked on ("ga
//! verder met de obsidian export") gets those sessions: when, how many turns,
//! what was asked first and how the last turn ended, with the ids to read
//! more. The recent-work sections look two weeks back; this looks at every
//! kept turn.
//!
//! A subject is a name, not an everyday word. A word or a run of words of the
//! prompt is one when the history
//!
//! - holds it in few turns (at most [`RARE_SHARE`] of them, at least two),
//! - writes it as a path part, a file name or an identifier (`obsidian/…`,
//!   `GraphView.tsx`, `spec_hierarchy`), and
//! - has a session that worked on it (three turns or more),
//!
//! and when the prompt is a request, not a document: a pasted plan, a
//! handoff or a log ([`DOCUMENT_WORDS`]) holds names by the dozen and is about
//! none of them, and neither is the path of a web address. Word counts alone
//! do not tell a name from a verb here: in a history with Dutch requests and
//! English answers "sneller" is as rare as "obsidian" (recall lab,
//! 2026-12-23).
//!
//! A person asks for a subject where a request of theirs names it at its
//! start ([`asks_for`]): the rest of a pasted plan, a host's notice and
//! another agent's message ask for nothing.
//!
//! The kept turns are not the whole history: the session registry holds the
//! chats of every agent, also the ones ax imported and kept no turn of (half
//! of a month's requests in the recall lab). This module reads the kept
//! turns; the caller hands it the registry's chats on the subject
//! ([`history_with`], [`subject_block_with`]) and it gives both as one.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use ax_utils::errors::{AxError, DatabaseError};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// Characters a page of the block may use.
pub const SUBJECT_BUDGET_CHARS: usize = 1_800;
/// A subject is in at most this share of the kept turns …
const RARE_SHARE: f64 = 0.03;
/// … or in this many, in a short history.
const RARE_MIN: i64 = 12;
/// Words of a prompt that are read for a subject.
const MAX_WORDS: usize = 60;
/// Turns a subject's history reads at most.
const MAX_TURNS: i64 = 400;
/// Turns of one session that make it a session that worked on the subject.
const WORKED_TURNS: usize = 3;
/// A prompt that says more words than this is a document (a pasted plan, a
/// handoff, a log), not a request: the longest request of the owner's first
/// prompts said 55, the shortest document 327 (recall lab, 2026-12-23).
const DOCUMENT_WORDS: usize = 120;
/// Sessions the first page names: in full, each with what was asked and how
/// it ended, the ones that asked something like the prompt, or else the one
/// the subject was last worked on; the others in one short line each, with
/// what they asked. The first page gave three sessions in full whatever they
/// asked: 16 of those 66 lines were about what the prompt asks, against 13
/// of the 25 that are in full now (recall lab, 2026-12-24). A later page
/// names up to twice as many in shorter lines. And the turns a page gives
/// once the sessions are given.
const SESSIONS_PER_PAGE: usize = 3;
/// Characters of a line that names a session with what it asked.
const POINTER_CHARS: usize = 170;
const MORE_SESSIONS_PER_PAGE: usize = 6;
const TURNS_PER_PAGE: usize = 5;
/// A subject the chat named stays its subject for this many later prompts …
const CARRIED_PROMPTS: u32 = 3;
/// … within this time, for a prompt of fewer words than this.
const CARRIED_MS: i64 = 2 * 3600 * 1000;
const CARRIED_MAX_WORDS: usize = 30;
/// Pages a chat gets of one subject by itself; after them one line says where
/// the rest is.
const MAX_PAGES: u32 = 4;
/// The same prompt again within this time gets the same page: the prompt hook
/// and the agent's own preflight both ask.
const SAME_PROMPT_MS: i64 = 120_000;
/// Chats the shown-state file keeps, and for how long.
const STATE_MAX_CHATS: usize = 60;
const STATE_MAX_AGE_MS: i64 = 7 * 24 * 3600 * 1000;
const STATE_FILE: &str = "subject-shown.json";

/// Words that are never a subject by themselves.
const STOP: &[&str] = &[
    "aan", "about", "after", "again", "alle", "alles", "also", "and", "are", "been", "before",
    "bij", "can", "could", "dan", "dat", "deze", "die", "dit", "does", "done", "door", "een",
    "even", "for", "from", "gaat", "geen", "gewoon", "had", "has", "have", "heb", "hebben", "het",
    "hoe", "into", "just", "kan", "like", "maar", "make", "met", "moet", "more", "naar", "need",
    "niet", "nog", "not", "ook", "omdat", "onder", "over", "please", "should", "some", "than",
    "that", "the", "their", "them", "then", "there", "they", "this", "tot", "uit", "van", "voor",
    "waar", "wanneer", "want", "was", "wat", "welke", "what", "when", "where", "which", "wil",
    "will", "with", "wordt", "worden", "would", "you", "your", "zijn", "zodat", "zou",
];

/// File endings that make a word a file name.
const EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "md", "mdc", "mdx", "json", "toml", "py", "sh",
    "ps1", "yml", "yaml", "css", "scss", "html", "sql", "astro", "png", "svg", "jpg", "txt",
    "lock", "db", "go", "java", "kt", "swift", "c", "h", "cpp", "cs", "rb", "php", "vue",
];

fn db_err(e: impl std::fmt::Display) -> AxError {
    AxError::Database(DatabaseError::new(e.to_string()))
}

/// How a candidate is written in the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    /// Parts joined by `_`: an identifier, never everyday language.
    Identifier,
    /// Parts joined by `-` or `.`: a name or a hyphenated word.
    Joined,
    /// Words next to each other.
    Words,
    /// One word.
    Word,
}

/// A word or run of words of a prompt that may name a subject.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    /// Its words, lower case, separated by one space.
    phrase: String,
    written: Written,
    /// Index of its first word and how many words it takes.
    at: usize,
    len: usize,
}

/// The lower-case words of `text` and what stands between each and the next.
fn words_and_glue(text: &str) -> (Vec<String>, Vec<String>) {
    let lower = text.to_lowercase();
    let mut words: Vec<String> = Vec::new();
    let mut glue: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut between = String::new();
    for c in lower.chars() {
        if c.is_alphanumeric() {
            if word.is_empty() && !words.is_empty() {
                glue.push(std::mem::take(&mut between));
            }
            word.push(c);
        } else {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            if !words.is_empty() {
                between.push(c);
            }
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    (words, glue)
}

/// A number, a version or a time: no part of a name.
fn is_number_like(part: &str) -> bool {
    part.chars().any(|c| c.is_ascii_digit())
        && part.chars().filter(|c| c.is_alphabetic()).count() <= 1
}

/// `prompt` without its fenced blocks and web addresses: pasted code, a log,
/// a page element or a link holds names the person did not ask about (a word
/// of a link's path was taken as a subject).
fn without_fences(prompt: &str) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut inside = false;
    for line in prompt.lines() {
        if line.trim_start().starts_with("```") {
            inside = !inside;
            continue;
        }
        if inside {
            continue;
        }
        for chunk in line.split_whitespace() {
            let lower = chunk.to_lowercase();
            if lower.contains("://") || lower.starts_with("www.") {
                continue;
            }
            out.push_str(chunk);
            out.push(' ');
        }
        out.push('\n');
    }
    out
}

/// Whether `words` are a document, not a request (see [`DOCUMENT_WORDS`]):
/// the words that say something are counted, fenced blocks and web addresses
/// apart.
fn is_document(words: &[String]) -> bool {
    words
        .iter()
        .filter(|w| w.chars().count() >= 4 && !STOP.contains(&w.as_str()) && !is_number_like(w))
        .nth(DOCUMENT_WORDS)
        .is_some()
}

/// The candidates of a prompt: names written as one (`spec_hierarchy`,
/// `headless-replication`), runs of two or three plain words, and single
/// words. A document has none: it is about none of the names it holds.
fn candidates(prompt: &str) -> Vec<Candidate> {
    let (words, glue) = words_and_glue(&without_fences(prompt));
    if is_document(&words) {
        return Vec::new();
    }
    let n = words.len().min(MAX_WORDS);
    let mut out = Vec::new();
    let mut in_compound = vec![false; n];
    let mut i = 0;
    while i < n {
        let mut j = i;
        let mut underscore = false;
        while j + 1 < n && matches!(glue[j].as_str(), "-" | "_" | ".") {
            underscore |= glue[j] == "_";
            j += 1;
        }
        if j > i {
            let parts = &words[i..=j];
            for flag in &mut in_compound[i..=j] {
                *flag = true;
            }
            if !parts.iter().any(|p| is_number_like(p)) {
                out.push(Candidate {
                    phrase: parts.join(" "),
                    written: if underscore {
                        Written::Identifier
                    } else {
                        Written::Joined
                    },
                    at: i,
                    len: j - i + 1,
                });
            }
        }
        i = j + 1;
    }
    let plain = |k: usize| !in_compound[k] && !is_number_like(&words[k]);
    for len in [3usize, 2] {
        for i in 0..n.saturating_sub(len - 1) {
            let run = i..i + len;
            if !run.clone().all(plain)
                || !glue[i..i + len - 1]
                    .iter()
                    .all(|g| !g.is_empty() && g.chars().all(char::is_whitespace))
                || run
                    .clone()
                    .any(|k| words[k].chars().count() < 3 || STOP.contains(&words[k].as_str()))
            {
                continue;
            }
            out.push(Candidate {
                phrase: words[run].join(" "),
                written: Written::Words,
                at: i,
                len,
            });
        }
    }
    for (i, word) in words.iter().enumerate().take(n) {
        if plain(i) && word.chars().count() >= 4 && !STOP.contains(&word.as_str()) {
            out.push(Candidate {
                phrase: word.clone(),
                written: Written::Word,
                at: i,
                len: 1,
            });
        }
    }
    out
}

/// Whether a person asks for `subject` (phrases, words separated by one
/// space) in `request`: one of them stands in its first [`MAX_WORDS`] words,
/// fenced blocks and web addresses apart. That is where a prompt is read for
/// a subject too: what a person asks for stands at the start, and a name
/// further down a pasted plan is one of dozens.
pub fn asks_for(request: &str, subject: &[String]) -> bool {
    if !is_person(request) {
        return false;
    }
    let (words, _) = words_and_glue(&without_fences(request));
    let mut opening = String::from(" ");
    for word in words.iter().take(MAX_WORDS) {
        opening.push_str(word);
        opening.push(' ');
    }
    subject
        .iter()
        .any(|phrase| opening.contains(&format!(" {phrase} ")))
}

/// A name a prompt may hold, for a store that judges it by its own history
/// (the session registry's chats).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameCandidate {
    /// Its words, lower case, separated by one space.
    pub phrase: String,
    /// Written as one name: parts joined by `_`, `-` or `.`.
    pub compound: bool,
    /// Joined by `_`: an identifier, never everyday language.
    pub identifier: bool,
}

/// The names a prompt may hold (see the module text), in the order written.
pub fn name_candidates(prompt: &str) -> Vec<NameCandidate> {
    candidates(prompt)
        .into_iter()
        .map(|c| NameCandidate {
            compound: matches!(c.written, Written::Identifier | Written::Joined),
            identifier: c.written == Written::Identifier,
            phrase: c.phrase,
        })
        .collect()
}

/// Whether `text` holds `phrase` (words separated by one space) as whole
/// words next to each other, however they are joined there: "qa board" is in
/// `qa_board/` and in "the QA-board".
pub fn holds(text: &str, phrase: &str) -> bool {
    flat(text).contains(&format!(" {phrase} "))
}

/// How many kept turns hold `phrase` (words separated by one space). A
/// caller that asks another store about a name asks this first: a name the
/// kept turns hold and [`subject_of`] did not take is no subject there either.
pub async fn kept_turns_with(pool: &SqlitePool, phrase: &str) -> Result<i64, AxError> {
    turns_with(pool, phrase).await
}

/// An FTS5 query for `phrase` as adjacent words in a turn's request or body.
fn fts_phrase(phrase: &str) -> String {
    format!("{{title body}} : \"{}\"", phrase.replace('"', ""))
}

/// How many kept turns hold `phrase`.
async fn turns_with(pool: &SqlitePool, phrase: &str) -> Result<i64, AxError> {
    let matcher = fts_phrase(phrase);
    crate::store::retry_locked(|| {
        sqlx::query_scalar(
            "SELECT count(*) FROM memories m
         WHERE m.kind = 'turn' AND COALESCE(m.enabled, 1) = 1
           AND m.rowid IN (SELECT rowid FROM memories_turns_fts WHERE memories_turns_fts MATCH ?1)",
        )
        .bind(matcher.as_str())
        .fetch_one(pool)
    })
    .await
    .map_err(db_err)
}

async fn kept_turns(pool: &SqlitePool) -> Result<i64, AxError> {
    sqlx::query_scalar(
        "SELECT count(*) FROM memories WHERE kind = 'turn' AND COALESCE(enabled, 1) = 1",
    )
    .fetch_one(pool)
    .await
    .map_err(db_err)
}

/// One kept turn that holds the subject.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubjectTurn {
    /// The turn memory: `ax_recall id=<id>` gives it in full.
    pub id: String,
    pub at_ms: i64,
    pub request: String,
    pub outcome: String,
    pub files: Vec<String>,
    /// The person's request itself names the subject.
    pub asked: bool,
}

/// A request of a session that reads like the prompt (see [`crate::asked`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlikeRequest {
    /// How alike it is to the prompt, in thousandths.
    pub like: u16,
    /// The turn memory, or `<chat>#<entry>` for a request of a recorded chat.
    pub id: String,
    pub at_ms: i64,
    pub request: String,
    /// How that turn ended; empty when none is kept.
    pub outcome: String,
    /// A request of a recorded chat: no turn memory holds it.
    pub chat: bool,
}

/// The turns of one chat on the subject, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubjectSession {
    /// The session id, `conv:<key>` for a turn that names only its chat key,
    /// or `day:<date>` for turns that name no chat.
    pub key: String,
    /// The session id, when the turns name one.
    pub session: String,
    /// The first request the session kept, whatever it was about: what the
    /// session set out to do. Empty when unknown.
    pub began: String,
    pub turns: Vec<SubjectTurn>,
    /// A chat of the session registry that ax kept no turn of: its turns are
    /// the requests and answers that hold the subject, `ax_history
    /// fromSession=<key>` gives the chat.
    pub chat: bool,
    /// The request of this session that reads most like the prompt, when one
    /// does ([`rank_alike`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alike: Option<AlikeRequest>,
}

impl SubjectSession {
    fn last_ms(&self) -> i64 {
        self.turns.last().map_or(0, |t| t.at_ms)
    }

    /// It worked on the subject: more than one turn holds it, or the person
    /// asked for it. One turn that only lists one of its files mentions it.
    pub fn worked(&self) -> bool {
        self.turns.len() >= 2 || self.turns.iter().any(|t| t.asked)
    }
}

/// A decision, fix or note the Vault keeps on the subject.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubjectMemory {
    pub id: String,
    pub kind: String,
    pub title: String,
}

/// What the kept turns hold on a subject.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubjectHistory {
    /// The subject as the prompt names it.
    pub subject: Vec<String>,
    /// Turns of the sessions that worked on it.
    pub turns: usize,
    pub first_ms: i64,
    pub last_ms: i64,
    /// The sessions that worked on it, in the order they are given: where it
    /// was last worked on, where it was worked on most, then the others by
    /// how much.
    pub sessions: Vec<SubjectSession>,
    /// Turns of other sessions that hold it once, in passing.
    pub mentions: usize,
    pub decisions: Vec<SubjectMemory>,
}

/// The request of a turn memory: its body up to the first labelled paragraph.
pub(crate) fn turn_request(title: &str, body: &str) -> String {
    const LABELS: &[&str] = &[
        "Request: ",
        "Conversation: ",
        "Chat: ",
        "Files: ",
        "Changes:",
        "Commits:",
        "Outcome: ",
    ];
    let mut parts: Vec<&str> = Vec::new();
    for paragraph in body.split("\n\n") {
        if LABELS.iter().any(|l| paragraph.trim_start().starts_with(l)) {
            break;
        }
        parts.push(paragraph);
    }
    let request = parts.join("\n\n");
    if request.trim().is_empty() {
        title.to_string()
    } else {
        request
    }
}

/// `text` as lower-case words with one space around each, to find a phrase in.
pub(crate) fn flat(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    let mut gap = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            gap = false;
        } else if !gap {
            out.push(' ');
            gap = true;
        }
    }
    if !gap {
        out.push(' ');
    }
    out
}

/// Whether `text` writes `phrase` as a path part or a file name: a whole
/// folder of a path, or the name of a file before its ending (`obsidian/…`,
/// `SpecsPage.test.ts`, `docs/specs/headless-replication/`). Two words with a
/// slash between them ("input/output") are no path.
pub fn written_as_name(text: &str, phrase: &str) -> bool {
    let lower = text.to_lowercase();
    lower
        .split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    ',' | ';' | '(' | ')' | '[' | ']' | '`' | '"' | '\'' | '<' | '>'
                )
        })
        .filter(|token| !token.is_empty())
        .any(|token| {
            let token = token.trim_end_matches(['.', ':']);
            let parts: Vec<&str> = token.split('/').filter(|p| !p.is_empty()).collect();
            let file_of = |part: &str| -> Option<String> {
                let (stem, rest) = part.split_once('.')?;
                let ending = rest.rsplit('.').next()?;
                EXTENSIONS.contains(&ending).then(|| stem.to_string())
            };
            let is_path = token.contains('/')
                && (token.ends_with('/')
                    || parts.len() >= 3
                    || parts.iter().any(|p| file_of(p).is_some()));
            parts.iter().any(|part| {
                let stem = match file_of(part) {
                    Some(stem) => stem,
                    None if is_path && !part.contains('.') => (*part).to_string(),
                    None => return false,
                };
                let name: String = stem
                    .chars()
                    .map(|c| if c == '-' || c == '_' { ' ' } else { c })
                    .collect();
                name == phrase
            })
        })
}

/// A turn memory as read: id, session, title, body, files (JSON), written at.
type TurnColumns = (String, Option<String>, String, String, Option<String>, i64);

struct Row {
    id: String,
    session: String,
    title: String,
    body: String,
    files: Vec<String>,
    at_ms: i64,
}

async fn rows_with(pool: &SqlitePool, phrase: &str) -> Result<Vec<Row>, AxError> {
    let matcher = fts_phrase(phrase);
    let rows: Vec<TurnColumns> = crate::store::retry_locked(|| {
        sqlx::query_as(
            "SELECT m.id, m.session_id, m.title, m.body, m.files, m.created_at FROM memories m
         WHERE m.kind = 'turn' AND COALESCE(m.enabled, 1) = 1
           AND m.rowid IN (SELECT rowid FROM memories_turns_fts WHERE memories_turns_fts MATCH ?1)
         ORDER BY m.created_at DESC LIMIT ?2",
        )
        .bind(matcher.as_str())
        .bind(MAX_TURNS)
        .fetch_all(pool)
    })
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|(id, session, title, body, files, at_ms)| Row {
            id,
            session: session.unwrap_or_default(),
            title,
            body,
            files: files
                .and_then(|f| serde_json::from_str(&f).ok())
                .unwrap_or_default(),
            at_ms,
        })
        .collect())
}

pub(crate) fn day_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}

/// The chat a turn belongs to (see [`SubjectSession::key`]).
fn chat_key(row: &Row) -> String {
    chat_key_of(&row.session, &row.body, row.at_ms)
}

/// [`chat_key`] from a turn memory's session, body and time.
pub(crate) fn chat_key_of(session: &str, body: &str, at_ms: i64) -> String {
    if !session.is_empty() {
        return session.to_string();
    }
    let before = body
        .split(crate::turns::OUTCOME_MARKER)
        .next()
        .unwrap_or("");
    for line in before.lines() {
        let line = line.trim();
        for label in ["Chat: ", crate::turns::CONVERSATION_PREFIX] {
            if let Some(rest) = line.strip_prefix(label) {
                let id = rest.split([',', ' ']).next().unwrap_or("").trim();
                if !id.is_empty() {
                    return format!("conv:{id}");
                }
            }
        }
    }
    format!("day:{}", day_of(at_ms))
}

/// The most turns one chat has among `rows`.
fn most_in_one_chat(rows: &[Row]) -> usize {
    let mut per: HashMap<String, usize> = HashMap::new();
    for row in rows {
        *per.entry(chat_key(row)).or_default() += 1;
    }
    per.into_values().max().unwrap_or(0)
}

/// The subject `prompt` names, as the history knows it: the rarest names it
/// holds (see the module text), at most three. Empty when it names none.
pub async fn subject_of(pool: &SqlitePool, prompt: &str) -> Result<Vec<String>, AxError> {
    let found = candidates(prompt);
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let total = kept_turns(pool).await?;
    if total < 2 {
        return Ok(Vec::new());
    }
    let most = ((total as f64 * RARE_SHARE) as i64).max(RARE_MIN);
    let mut counts: HashMap<String, i64> = HashMap::new();
    // Single words first: a run of words is in no more turns than each of them.
    let mut ordered: Vec<&Candidate> = found.iter().collect();
    ordered.sort_by_key(|c| c.len);
    let mut scored: Vec<(f64, &Candidate)> = Vec::new();
    for cand in ordered {
        if cand.written == Written::Words
            && cand
                .phrase
                .split(' ')
                .any(|w| counts.get(w).is_some_and(|n| *n < 2))
        {
            continue;
        }
        let count = match counts.get(&cand.phrase) {
            Some(n) => *n,
            None => {
                let n = turns_with(pool, &cand.phrase).await?;
                counts.insert(cand.phrase.clone(), n);
                n
            }
        };
        if count < 2 || count > most {
            continue;
        }
        let rows = rows_with(pool, &cand.phrase).await?;
        if most_in_one_chat(&rows) < WORKED_TURNS {
            continue;
        }
        if cand.written != Written::Identifier {
            let named = rows
                .iter()
                .filter(|r| written_as_name(&r.body, &cand.phrase))
                .take(2)
                .count();
            if named < 2 {
                continue;
            }
        }
        let weight = ((total as f64 + 1.0) / (count as f64 + 0.5)).ln();
        scored.push((weight, cand));
    }
    // A word inside a longer name that is a subject too is not one by itself.
    let taken: Vec<(usize, usize)> = scored
        .iter()
        .filter(|(_, c)| c.len > 1)
        .map(|(_, c)| (c.at, c.at + c.len))
        .collect();
    scored.retain(|(_, c)| {
        !taken.iter().any(|(from, to)| {
            (c.at, c.at + c.len) != (*from, *to) && c.at >= *from && c.at + c.len <= *to
        })
    });
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.at.cmp(&b.1.at)));
    let Some(best) = scored.first().map(|s| s.0) else {
        return Ok(Vec::new());
    };
    let mut subject: Vec<String> = Vec::new();
    for (weight, cand) in scored {
        if weight >= 0.75 * best && !subject.contains(&cand.phrase) {
            subject.push(cand.phrase.clone());
        }
        if subject.len() == 3 {
            break;
        }
    }
    Ok(subject)
}

/// A request a person wrote: not an agent's hand-back or a host's notice.
pub fn is_person(request: &str) -> bool {
    let r = request.trim_start();
    !r.is_empty() && !r.starts_with('<') && !crate::intel::is_unlabelled_notification(r)
}

/// The first request a person wrote in `session`, of the first three it kept.
async fn first_request_of(pool: &SqlitePool, session: &str) -> String {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT title, body FROM memories
         WHERE kind = 'turn' AND COALESCE(enabled, 1) = 1 AND session_id = ?1
         ORDER BY created_at LIMIT 3",
    )
    .bind(session)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    rows.iter()
        .map(|(title, body)| turn_request(title, body))
        .find(|request| is_person(request))
        .unwrap_or_default()
}

/// Kinds of Vault memory that a subject's block names.
const DECISION_KINDS: &str =
    "('decision','convention','fix','bug_fix','lesson','preference','note','architecture')";

/// The Vault's decisions, fixes and notes whose title or tags hold `phrase`.
async fn decisions_on(pool: &SqlitePool, phrase: &str, limit: i64) -> Vec<SubjectMemory> {
    let words: Vec<&str> = phrase
        .split(' ')
        .filter(|w| w.chars().count() >= 3)
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut sql = format!(
        "SELECT id, kind, title FROM memories WHERE COALESCE(enabled, 1) = 1 AND kind IN {DECISION_KINDS}"
    );
    for _ in &words {
        sql.push_str(" AND (lower(title) LIKE ? OR lower(tags) LIKE ?)");
    }
    sql.push_str(" ORDER BY updated_at DESC LIMIT ?");
    let mut query = sqlx::query_as::<_, (String, String, String)>(sqlx::AssertSqlSafe(sql));
    for word in &words {
        let like = format!("%{word}%");
        query = query.bind(like.clone()).bind(like);
    }
    query
        .bind(limit)
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(id, kind, title)| SubjectMemory { id, kind, title })
        .collect()
}

/// What the kept turns hold on `subject` (phrases as [`subject_of`] gives
/// them), without the turns of `own`, the chat that asks: its context has
/// them. `None` when no other session worked on any of them.
pub async fn history_of(
    pool: &SqlitePool,
    subject: &[String],
    own: &str,
) -> Result<Option<SubjectHistory>, AxError> {
    let own: Vec<String> = Some(own.to_string())
        .filter(|id| !id.is_empty())
        .into_iter()
        .collect();
    history_with(pool, subject, &own, Vec::new()).await
}

/// The agent's own id of a chat: the registry writes an imported chat as
/// `cur_<id>`, `vsc_<id>` and so on.
pub(crate) fn bare_id(session: &str) -> &str {
    match session.split_once('_') {
        Some((prefix, rest))
            if rest.len() >= 8
                && !prefix.is_empty()
                && prefix.chars().all(|c| c.is_ascii_lowercase()) =>
        {
            rest
        }
        _ => session,
    }
}

/// The start of a request as two stores write it, to know one turn in both.
/// Empty for a request too short to tell ("ja", "ga door").
pub(crate) fn request_key(request: &str) -> String {
    let text = flat(request);
    let key: String = text.trim().chars().take(60).collect();
    if key.chars().count() < 20 {
        String::new()
    } else {
        key
    }
}

/// [`history_of`] with the chats of another store on the subject (`chats`,
/// each marked [`SubjectSession::chat`]): the session registry holds chats ax
/// kept no turn of. A chat the kept turns have too is given once, from the
/// kept turns: by its session id, and turn by turn by the request both hold.
/// `own` are the ids of the chat that asks: one chat has several, the host's
/// for what its hooks record, ax's for the agent's own calls, an importer's.
pub async fn history_with(
    pool: &SqlitePool,
    subject: &[String],
    own: &[String],
    chats: Vec<SubjectSession>,
) -> Result<Option<SubjectHistory>, AxError> {
    let is_own = |session: &str| {
        !session.is_empty()
            && own
                .iter()
                .any(|id| id == session || bare_id(id) == bare_id(session))
    };
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    for phrase in subject {
        for row in rows_with(pool, phrase).await? {
            if !is_own(&row.session) {
                rows.entry(row.id.clone()).or_insert(row);
            }
        }
    }
    if rows.is_empty() && chats.is_empty() {
        return Ok(None);
    }
    let mut by_chat: BTreeMap<String, SubjectSession> = BTreeMap::new();
    for row in rows.into_values() {
        let key = chat_key(&row);
        let request = turn_request(&row.title, &row.body);
        let asked = asks_for(&request, subject);
        let turn = SubjectTurn {
            id: row.id.clone(),
            at_ms: row.at_ms,
            request,
            outcome: crate::turns::turn_outcome(&row.body)
                .unwrap_or("")
                .to_string(),
            files: row.files.clone(),
            asked,
        };
        by_chat
            .entry(key.clone())
            .or_insert_with(|| SubjectSession {
                key,
                session: row.session.clone(),
                began: String::new(),
                turns: Vec::new(),
                chat: false,
                alike: None,
            })
            .turns
            .push(turn);
    }
    // What the kept turns have: a chat of the other store is not said twice.
    let mut kept_ids: BTreeSet<String> = BTreeSet::new();
    let mut kept_requests: BTreeSet<String> = BTreeSet::new();
    for s in by_chat.values() {
        if !s.session.is_empty() {
            kept_ids.insert(s.session.clone());
        }
        if let Some(("conv", id)) = s.key.split_once(':') {
            kept_ids.insert(id.to_string());
        }
        for t in &s.turns {
            let key = request_key(&t.request);
            if !key.is_empty() {
                kept_requests.insert(key);
            }
        }
    }
    let (mut sessions, passing): (Vec<SubjectSession>, Vec<SubjectSession>) =
        by_chat.into_values().partition(SubjectSession::worked);
    let mut mentions: usize = passing.iter().map(|s| s.turns.len()).sum();
    for s in &mut sessions {
        s.turns.sort_by_key(|t| t.at_ms);
        if !s.session.is_empty() {
            s.began = first_request_of(pool, &s.session).await;
        }
    }
    // One chat read by two importers is in the registry twice (`cur_<id>`
    // and `curide_<id>`): the one with the most on the subject is the chat.
    let mut chats = chats;
    chats.sort_by_key(|c| std::cmp::Reverse(c.turns.len()));
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for mut chat in chats {
        if is_own(&chat.session)
            || kept_ids.contains(&chat.session)
            || kept_ids.contains(bare_id(&chat.session))
            || !seen.insert(bare_id(&chat.session).to_string())
        {
            continue;
        }
        chat.chat = true;
        chat.turns.retain(|t| {
            let key = request_key(&t.request);
            key.is_empty() || !kept_requests.contains(&key)
        });
        chat.turns.sort_by_key(|t| t.at_ms);
        if chat.worked() {
            sessions.push(chat);
        } else {
            mentions += chat.turns.len();
        }
    }
    if sessions.is_empty() {
        return Ok(None);
    }
    let turns: usize = sessions.iter().map(|s| s.turns.len()).sum();
    let first_ms = sessions
        .iter()
        .filter_map(|s| s.turns.first().map(|t| t.at_ms))
        .min()
        .unwrap_or(0);
    let last_ms = sessions
        .iter()
        .map(SubjectSession::last_ms)
        .max()
        .unwrap_or(0);
    // Where it was last worked on, where it was worked on most, then the
    // others by how much.
    sessions.sort_by(|a, b| {
        b.turns
            .len()
            .cmp(&a.turns.len())
            .then(b.last_ms().cmp(&a.last_ms()))
    });
    // "Last worked on" is a session that asked for it or spent three turns
    // on it: two turns that name it in passing are no place it was left.
    let strong =
        |s: &SubjectSession| s.turns.len() >= WORKED_TURNS || s.turns.iter().any(|t| t.asked);
    if let Some(last) = sessions
        .iter()
        .enumerate()
        .filter(|(_, s)| strong(s))
        .max_by_key(|(_, s)| s.last_ms())
        .or_else(|| sessions.iter().enumerate().max_by_key(|(_, s)| s.last_ms()))
        .map(|(i, _)| i)
    {
        let session = sessions.remove(last);
        sessions.insert(0, session);
    }
    // The first page names three sessions. A kept session says what was
    // changed and how the turn ended as ax wrote it down; a chat only what
    // was said. So one chat is on that page, more only where the kept
    // sessions do not fill it. Without this a word many chats use ("azure")
    // had no kept session on its first page (real-prompt replay, 2026-12-23).
    let mut kept_left = sessions.iter().filter(|s| !s.chat).count();
    let (mut first, mut rest): (Vec<SubjectSession>, Vec<SubjectSession>) =
        (Vec::new(), Vec::new());
    let mut chats_first = 0;
    for session in sessions {
        let slots = SESSIONS_PER_PAGE.saturating_sub(first.len());
        if slots == 0 {
            rest.push(session);
        } else if !session.chat {
            kept_left -= 1;
            first.push(session);
        } else if chats_first == 0 || kept_left < slots {
            chats_first += 1;
            first.push(session);
        } else {
            rest.push(session);
        }
    }
    first.append(&mut rest);
    let sessions = first;
    let mut decisions: Vec<SubjectMemory> = Vec::new();
    for phrase in subject {
        for memory in decisions_on(pool, phrase, 3).await {
            if decisions.len() < 3 && !decisions.iter().any(|d| d.id == memory.id) {
                decisions.push(memory);
            }
        }
    }
    Ok(Some(SubjectHistory {
        subject: subject.to_vec(),
        turns,
        first_ms,
        last_ms,
        sessions,
        mentions,
        decisions,
    }))
}

/// Puts the sessions first that asked something like the prompt: `alike` are
/// the requests of other chats that read like it ([`crate::asked`], from
/// [`crate::asked::LIKE_SUBJECT`] on). Of 15 such requests on the first
/// prompts of real chats, 12 were about what the prompt asks; the session
/// the subject was last worked on, which came first whatever it asked,
/// was in 6 of 16 cases (recall lab, 2026-12-24). The others keep their
/// order.
pub fn rank_alike(h: &mut SubjectHistory, alike: &[crate::asked::Asked]) {
    use crate::asked::Asked;
    let of_session = |s: &SubjectSession, a: &Asked| {
        let key = a.key.strip_prefix("conv:").unwrap_or(&a.key);
        let own = s.key.strip_prefix("conv:").unwrap_or(&s.key);
        s.turns.iter().any(|t| t.id == a.id)
            || a.key == s.key
            || (!a.key.starts_with("day:") && bare_id(key) == bare_id(own))
    };
    // The requests of each session that read like the prompt, the most alike first.
    let per: Vec<Vec<&Asked>> = h
        .sessions
        .iter()
        .map(|s| {
            let mut of: Vec<&Asked> = alike
                .iter()
                .filter(|a| a.like >= crate::asked::LIKE_SUBJECT && of_session(s, a))
                .collect();
            of.sort_by(|a, b| b.like.total_cmp(&a.like).then(b.at_ms.cmp(&a.at_ms)));
            of
        })
        .collect();
    // One request is one thing asked: the kept turn of a request and the
    // recorded chat that holds the same request gave it twice (first prompts,
    // 2026-12-24). The session with the most alike request takes it, a kept
    // one before a chat; the other gives its next request, if it has one.
    let mut order: Vec<usize> = (0..per.len()).filter(|i| !per[*i].is_empty()).collect();
    order.sort_by(|a, b| {
        per[*b][0]
            .like
            .total_cmp(&per[*a][0].like)
            .then(h.sessions[*a].chat.cmp(&h.sessions[*b].chat))
    });
    let mut said: BTreeSet<String> = BTreeSet::new();
    for s in &mut h.sessions {
        s.alike = None;
    }
    for i in order {
        let Some(a) = per[i].iter().find(|a| {
            let key = request_key(&a.request);
            key.is_empty() || !said.contains(&key)
        }) else {
            continue;
        };
        said.insert(request_key(&a.request));
        h.sessions[i].alike = Some(AlikeRequest {
            like: (a.like * 1000.0).round() as u16,
            id: a.id.clone(),
            at_ms: a.at_ms,
            request: a.request.clone(),
            outcome: a.outcome.clone(),
            chat: a.chat,
        });
    }
    // Stable: the sessions that asked nothing alike stay as they were.
    h.sessions
        .sort_by_key(|s| std::cmp::Reverse(s.alike.as_ref().map_or(0, |a| a.like)));
}

/// [`subject_of`] and [`history_of`] in one: what the history holds on what
/// `prompt` names.
pub async fn subject_history(
    pool: &SqlitePool,
    prompt: &str,
) -> Result<Option<SubjectHistory>, AxError> {
    let subject = subject_of(pool, prompt).await?;
    if subject.is_empty() {
        return Ok(None);
    }
    history_of(pool, &subject, "").await
}

pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn clip(text: &str, max: usize) -> String {
    let line = one_line(text);
    if line.chars().count() <= max {
        return line;
    }
    let mut out: String = line.chars().take(max).collect();
    out.push('…');
    out
}

/// The end of `text`, where a reply says what was done and what is open.
pub(crate) fn clip_end(text: &str, max: usize) -> String {
    let line = one_line(text);
    let count = line.chars().count();
    if count <= max {
        return line;
    }
    let tail: String = line.chars().skip(count - max).collect();
    format!("…{tail}")
}

fn label(h: &SubjectHistory) -> String {
    h.subject
        .iter()
        .map(|s| format!("\"{s}\""))
        .collect::<Vec<_>>()
        .join(" / ")
}

fn name_of(s: &SubjectSession) -> String {
    if s.chat {
        return format!("chat {}", s.key);
    }
    match s.key.split_once(':') {
        Some(("conv", key)) => format!("chat {key}"),
        Some(("day", _)) => "turns that name no chat".to_string(),
        _ => format!("session {}", s.key),
    }
}

/// The turn a session line says the end of: its last one with an outcome.
fn ended(s: &SubjectSession) -> Option<&SubjectTurn> {
    s.turns.iter().rev().find(|t| !t.outcome.trim().is_empty())
}

/// The line of a session that asked something like the prompt: that request
/// and how its turn ended.
fn alike_line(s: &SubjectSession, alike: &AlikeRequest, room: usize) -> String {
    let head = format!(
        "- {}, {}, {} turn(s) on it. ",
        day_of(alike.at_ms),
        name_of(s),
        s.turns.len()
    );
    // A kept turn is read in full by its id; a chat's request by the id of
    // its chat, in the line.
    let tail = if alike.chat {
        String::new()
    } else {
        format!(" Turn: {}.", alike.id)
    };
    let left = room.saturating_sub(head.chars().count() + tail.chars().count());
    let ask_room = (left / 2).clamp(60, 220);
    // 52: the words and marks around the two quotes.
    let end_room = left.saturating_sub(ask_room + 52).clamp(80, 420);
    let mut line = format!(
        "{head}Asked there, like this prompt: \"{}\"",
        clip(&alike.request, ask_room)
    );
    if !alike.outcome.trim().is_empty() {
        line.push_str(&format!(
            ". It ended: \"{}\"",
            clip_end(&alike.outcome, end_room)
        ));
    }
    line.push('.');
    line.push_str(&tail);
    line
}

/// A session named with what it asked and no more: `ax_history
/// fromSession=<id>` or the turn gives the rest.
fn pointer_line(s: &SubjectSession) -> String {
    let (Some(first), Some(last)) = (s.turns.first(), s.turns.last()) else {
        return String::new();
    };
    let when = if day_of(first.at_ms) == day_of(last.at_ms) {
        day_of(first.at_ms)
    } else {
        format!("{} – {}", day_of(first.at_ms), day_of(last.at_ms))
    };
    let head = format!("- {when}, {}, {} turn(s) on it", name_of(s), s.turns.len());
    // A day of turns that name no chat has no id of its own: its turn has.
    let tail = if s.key.starts_with("day:") {
        format!(" Turn: {}.", ended(s).unwrap_or(last).id)
    } else {
        String::new()
    };
    let named = s.turns.iter().find(|t| t.asked);
    let ask = named
        .or_else(|| s.turns.iter().find(|t| is_person(&t.request)))
        .map(|t| t.request.as_str())
        .or_else(|| (!s.began.trim().is_empty()).then_some(s.began.as_str()));
    // 5: the colon, the quotes and the full stop.
    let room = POINTER_CHARS.saturating_sub(head.chars().count() + tail.chars().count() + 5);
    match ask {
        Some(ask) => format!("{head}: \"{}\".{tail}", clip(ask, room.max(40))),
        None => format!("{head}.{tail}"),
    }
}

fn session_line(s: &SubjectSession, room: usize) -> String {
    if let Some(alike) = &s.alike {
        return alike_line(s, alike, room);
    }
    let (Some(first), Some(last)) = (s.turns.first(), s.turns.last()) else {
        return String::new();
    };
    let when = if day_of(first.at_ms) == day_of(last.at_ms) {
        day_of(first.at_ms)
    } else {
        format!("{} – {}", day_of(first.at_ms), day_of(last.at_ms))
    };
    let head = format!(
        "- {when}, {}, {} turn(s) on it. ",
        name_of(s),
        s.turns.len()
    );
    let end = ended(s);
    // A kept turn is read in full by its id; a chat by its own id, in the line.
    let tail = if s.chat {
        String::new()
    } else {
        format!(" Turn: {}.", end.unwrap_or(last).id)
    };
    let left = room.saturating_sub(head.chars().count() + tail.chars().count());
    // What was asked for: the first request that names the subject. A session
    // whose requests do not name it ("yes, rebuild") says what it began with.
    let named = s.turns.iter().find(|t| t.asked);
    // Only what a person wrote: a host's notice or another agent's message
    // was shown as what was asked (real first prompts, 2026-12-23).
    let ask = named.or_else(|| s.turns.iter().find(|t| is_person(&t.request)));
    let ask_room = (left / 3).clamp(60, 160);
    // 40: the words and marks around the two quotes.
    let end_room = left.saturating_sub(ask_room + 40).clamp(80, 420);
    let mut line = match (named, ask) {
        (None, _) if !s.began.trim().is_empty() => {
            format!("{head}It began with: \"{}\"", clip(&s.began, ask_room))
        }
        (_, Some(ask)) => format!("{head}Asked: \"{}\"", clip(&ask.request, ask_room)),
        (_, None) => head.trim_end().trim_end_matches('.').to_string(),
    };
    match end {
        Some(end) => line.push_str(&format!(
            ". It ended: \"{}\"",
            clip_end(&end.outcome, end_room)
        )),
        None if is_person(&last.request) && ask.is_none_or(|a| a.id != last.id) => line.push_str(
            &format!(". Last asked: \"{}\"", clip(&last.request, end_room)),
        ),
        // Nothing a person asked and no ending is kept: the line said the
        // session's id and no more. The files of its last turn that changed
        // any say what part it worked on.
        None if ask.is_none() && s.began.trim().is_empty() => {
            if let Some(turn) = s.turns.iter().rev().find(|t| !t.files.is_empty()) {
                let shown: Vec<&str> = turn.files.iter().take(3).map(String::as_str).collect();
                line.push_str(&format!(". Files of its last turn: {}", shown.join(", ")));
                if turn.files.len() > shown.len() {
                    line.push_str(&format!(" (+{})", turn.files.len() - shown.len()));
                }
            }
        }
        None => {}
    }
    line.push('.');
    line.push_str(&tail);
    line
}

fn turn_line(t: &SubjectTurn, chat: bool) -> String {
    // A turn a host's notice or another agent's message started says so.
    let request = if is_person(&t.request) {
        format!("\"{}\"", clip(&t.request, 110))
    } else {
        "(no request of the person)".to_string()
    };
    let mut line = if chat {
        format!("- {}: {request}", day_of(t.at_ms))
    } else {
        format!("- {} {}: {request}", day_of(t.at_ms), t.id)
    };
    if !t.outcome.trim().is_empty() {
        line.push_str(&format!(" → \"{}\"", clip_end(&t.outcome, 200)));
    }
    if !t.files.is_empty() {
        let shown: Vec<&str> = t.files.iter().take(3).map(String::as_str).collect();
        line.push_str(&format!(". Files: {}", shown.join(", ")));
        if t.files.len() > shown.len() {
            line.push_str(&format!(" (+{})", t.files.len() - shown.len()));
        }
    }
    line
}

/// One page of the block: the sessions that worked on the subject and are not
/// given yet (the key of each is in `shown` once it is), then their turns.
/// Returns the text and what it gives, to add to `shown`; `None` when
/// everything was given. `elsewhere` says whether a session is in this
/// preflight already (another section names it).
pub fn format_page(
    h: &SubjectHistory,
    shown: &BTreeSet<String>,
    elsewhere: &dyn Fn(&str) -> bool,
    budget: usize,
) -> Option<(String, Vec<String>)> {
    format_page_at(h, shown, elsewhere, budget, false)
}

/// [`format_page`]; with `turns_first` the page gives the turns of the
/// sessions the chat already has before it names more sessions. A subject
/// many sessions worked on would otherwise spend every page on naming them,
/// and a follow-up ("welke bestanden hadden we aangepast?") asks for the
/// turns of the ones it has.
pub fn format_page_at(
    h: &SubjectHistory,
    shown: &BTreeSet<String>,
    elsewhere: &dyn Fn(&str) -> bool,
    budget: usize,
    turns_first: bool,
) -> Option<(String, Vec<String>)> {
    let fresh = !shown.iter().any(|k| k.starts_with("s:"));
    let has = |s: &SubjectSession| shown.contains(&format!("s:{}", s.key));
    let turns_first = turns_first
        && h.sessions.iter().any(|s| {
            has(s)
                && !(!s.session.is_empty() && elsewhere(&s.session))
                && s.turns
                    .iter()
                    .any(|t| !shown.contains(&format!("t:{}", t.id)))
        });
    let chats = h.sessions.iter().any(|s| s.chat);
    let mut out = if fresh {
        let mut head = format!(
            "Earlier work on {}, from every kept turn{}: {} turn(s) in {} session(s) that worked on it, {} – {}",
            label(h),
            if chats { " and recorded chat" } else { "" },
            h.turns,
            h.sessions.len(),
            day_of(h.first_ms),
            day_of(h.last_ms)
        );
        if h.mentions > 0 {
            head.push_str(&format!(
                "; {} more turn(s) mention it in passing",
                h.mentions
            ));
        }
        head.push_str(".\n");
        head
    } else {
        format!(
            "More earlier work on {} (the first part is earlier in this chat):\n",
            label(h)
        )
    };
    let foot = format!(
        "All of it: ax_history query=\"{}\". A turn in full: ax_recall id=<turn>. A session{}: ax_history fromSession=<{}>.",
        h.subject.first().map_or("", String::as_str),
        if chats { " or a chat" } else { "" },
        if chats { "id" } else { "session" }
    );
    let room = budget.saturating_sub(out.chars().count() + foot.chars().count() + 1);
    let mut given: Vec<String> = Vec::new();
    let mut used = 0usize;
    let pending: Vec<&SubjectSession> = h
        .sessions
        .iter()
        .filter(|s| !shown.contains(&format!("s:{}", s.key)))
        .collect();
    let said_here = |s: &SubjectSession| s.session.is_empty() || !elsewhere(&s.session);
    // The first page gives in full the sessions that asked something like the
    // prompt (the first ones, see [`rank_alike`]), or else the one the
    // subject was last worked on, and names the next ones up to three in all
    // with what each asked. A later page gives its sessions in shorter lines.
    let (full, per_page) = if fresh {
        let alike = pending
            .iter()
            .filter(|s| s.alike.is_some() && said_here(s))
            .count();
        (alike.clamp(1, SESSIONS_PER_PAGE), SESSIONS_PER_PAGE)
    } else {
        (MORE_SESSIONS_PER_PAGE, MORE_SESSIONS_PER_PAGE)
    };
    let to_say = pending.iter().filter(|s| said_here(s)).count();
    let pointers = per_page.min(to_say).saturating_sub(full);
    // 72: the line that says how many more sessions there are.
    let share = room.saturating_sub(72 + pointers * POINTER_CHARS) / full.min(to_say).max(1);
    let mut sessions = 0;
    for s in &pending {
        if sessions == per_page || turns_first {
            break;
        }
        // A session another section of this preflight gives is not said twice.
        if !said_here(s) {
            given.push(format!("s:{}", s.key));
            continue;
        }
        let in_full = sessions < full;
        let line = if in_full {
            session_line(s, share)
        } else {
            pointer_line(s)
        };
        if sessions > 0 && used + line.chars().count() + 1 > room {
            break;
        }
        used += line.chars().count() + 1;
        out.push_str(&line);
        out.push('\n');
        given.push(format!("s:{}", s.key));
        // The turn whose end the line says.
        if in_full {
            let turn = match &s.alike {
                Some(alike) => s.turns.iter().find(|t| t.id == alike.id),
                None => ended(s).or(s.turns.last()),
            };
            if let Some(turn) = turn {
                given.push(format!("t:{}", turn.id));
            }
        }
        sessions += 1;
    }
    let left = pending
        .len()
        .saturating_sub(given.iter().filter(|g| g.starts_with("s:")).count());
    if sessions > 0 && left > 0 {
        let note =
            format!("- ({left} more session(s) worked on it: later prompts on this give them.)\n");
        used += note.chars().count();
        out.push_str(&note);
    }
    // What the Vault keeps on it, once.
    if fresh && sessions > 0 {
        for d in &h.decisions {
            let line = format!("- Kept {}: {} ({})\n", d.kind, clip(&d.title, 120), d.id);
            if used + line.chars().count() > room {
                break;
            }
            used += line.chars().count();
            out.push_str(&line);
        }
    }
    // The sessions are given: their turns, newest first, in the same order.
    // With the last sessions too, when the page has room left.
    if sessions == 0 || (left == 0 && room.saturating_sub(used) >= 300) {
        let mut turns = 0;
        'all: for s in &h.sessions {
            if !s.session.is_empty() && elsewhere(&s.session) {
                continue;
            }
            // Only of a session the chat has a line of.
            if !has(s) && !given.contains(&format!("s:{}", s.key)) {
                continue;
            }
            let todo: Vec<&SubjectTurn> = s
                .turns
                .iter()
                .rev()
                .filter(|t| {
                    let key = format!("t:{}", t.id);
                    !shown.contains(&key) && !given.contains(&key)
                })
                .collect();
            if todo.is_empty() {
                continue;
            }
            let head = format!("Turns of {} on it, newest first:\n", name_of(s));
            if turns > 0 && used + head.chars().count() > room {
                break;
            }
            out.push_str(&head);
            used += head.chars().count();
            for t in todo {
                let line = turn_line(t, s.chat);
                if turns == TURNS_PER_PAGE || (turns > 0 && used + line.chars().count() + 1 > room)
                {
                    break 'all;
                }
                used += line.chars().count() + 1;
                out.push_str(&line);
                out.push('\n');
                given.push(format!("t:{}", t.id));
                turns += 1;
            }
        }
        if turns == 0 && sessions == 0 {
            return None;
        }
        if turns_first && left > 0 {
            out.push_str(&format!(
                "- ({left} more session(s) worked on it: the next prompt on this gives them.)\n"
            ));
        }
    }
    out.push_str(&foot);
    Some((out, given))
}

// ------------------------------------------------------------ what a chat got

/// What one chat got of a subject.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatState {
    subject: Vec<String>,
    shown: BTreeSet<String>,
    at_ms: i64,
    /// Later prompts that named no subject of their own.
    carried: u32,
    /// Pages given of this subject, and whether the closing line was.
    #[serde(default)]
    pages: u32,
    #[serde(default)]
    closed: bool,
    /// The last page named sessions: the next one gives their turns first.
    #[serde(default)]
    turns_next: bool,
    /// Other ids this chat is known by: the host's, an importer's.
    #[serde(default)]
    aliases: BTreeSet<String>,
    /// The last prompt and the page it got.
    prompt: String,
    page: String,
}

fn state_path(root: &Path) -> std::path::PathBuf {
    crate::intel::intel_dir(root).join(STATE_FILE)
}

fn load_state(root: &Path) -> HashMap<String, ChatState> {
    std::fs::read_to_string(state_path(root))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_state(root: &Path, mut state: HashMap<String, ChatState>, now_ms: i64) {
    state.retain(|_, s| now_ms - s.at_ms <= STATE_MAX_AGE_MS);
    if state.len() > STATE_MAX_CHATS {
        let mut by_age: Vec<(String, i64)> =
            state.iter().map(|(k, s)| (k.clone(), s.at_ms)).collect();
        by_age.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        for (key, _) in by_age.into_iter().skip(STATE_MAX_CHATS) {
            state.remove(&key);
        }
    }
    let path = state_path(root);
    if let Some(dir) = path.parent() {
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
    }
    if let Ok(raw) = serde_json::to_string(&state) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, raw).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// The block for a prompt of chat `session`: the next page of what the kept
/// turns hold on the subject the prompt names, or, for a short follow-up that
/// names none, on the subject the chat named just before. A chat gets every
/// session and turn once, four pages of a subject at most and then one line
/// that says where the rest is; the same prompt asked twice within two minutes
/// gets the same page, and under another chat id (the prompt hook, then the
/// agent's own preflight) nothing: it was just given. `elsewhere` is the text
/// this preflight already holds: a session it names is not given again.
/// `None` when the prompt has no subject in the history or all was given.
pub async fn subject_block(
    pool: &SqlitePool,
    root: &Path,
    prompt: &str,
    session: &str,
    elsewhere: &str,
    now_ms: i64,
) -> Option<String> {
    let named = subject_of(pool, prompt).await.ok()?;
    subject_block_with(
        pool,
        root,
        prompt,
        session,
        elsewhere,
        now_ms,
        named,
        Vec::new(),
        Vec::new(),
        &[],
    )
    .await
}

/// The page a chat of the project got for this very prompt a moment ago (the
/// prompt hook asked, or the same call again): [`subject_block_with`] then
/// gives that page or nothing, so a caller need not look anything up for it,
/// and what the page names is in the chat already.
pub fn given_page(root: &Path, session: &str, prompt: &str, now_ms: i64) -> Option<String> {
    let asked = one_line(prompt);
    if session.is_empty() || asked.is_empty() {
        return None;
    }
    load_state(root)
        .into_values()
        .filter(|s| {
            !s.page.is_empty()
                && s.prompt == asked
                && (0..=SAME_PROMPT_MS).contains(&(now_ms - s.at_ms))
        })
        .max_by_key(|s| s.at_ms)
        .map(|s| s.page)
}

/// The other ids chat `session` is known by, as far as an earlier prompt of
/// it showed them: a caller that reads another store leaves those out there.
pub fn known_aliases(root: &Path, session: &str) -> Vec<String> {
    if session.is_empty() {
        return Vec::new();
    }
    load_state(root)
        .remove(session)
        .map(|state| state.aliases.into_iter().collect())
        .unwrap_or_default()
}

/// The subject a short follow-up of chat `session` is about when it names
/// none itself: the one the chat named just before. A caller that reads
/// another store asks this to know what to read there.
pub fn carried_subject(
    root: &Path,
    session: &str,
    prompt: &str,
    now_ms: i64,
) -> Option<Vec<String>> {
    let asked = one_line(prompt);
    if session.is_empty() || asked.is_empty() {
        return None;
    }
    let state = load_state(root).remove(session)?;
    follows(&state, &asked, now_ms).then_some(state.subject)
}

/// Whether a prompt that names no subject goes on about the chat's own.
fn follows(state: &ChatState, asked: &str, now_ms: i64) -> bool {
    !state.subject.is_empty()
        && state.carried < CARRIED_PROMPTS
        && now_ms - state.at_ms <= CARRIED_MS
        && asked.split_whitespace().count() < CARRIED_MAX_WORDS
}

/// [`subject_block`] for a caller that reads another store too. `named` is
/// the subject the prompt names, in the kept turns ([`subject_of`]) or in
/// that store; empty when it names none. `chats` are that store's chats on
/// the subject the block is about: `named`, or [`carried_subject`]. `aliases`
/// are other ids of this chat the caller found (the session that just
/// recorded this very prompt): their turns are the chat's own and are left
/// out, now and for its later prompts.
#[allow(clippy::too_many_arguments)]
pub async fn subject_block_with(
    pool: &SqlitePool,
    root: &Path,
    prompt: &str,
    session: &str,
    elsewhere: &str,
    now_ms: i64,
    named: Vec<String>,
    chats: Vec<SubjectSession>,
    aliases: Vec<String>,
    alike: &[crate::asked::Asked],
) -> Option<String> {
    let asked = one_line(prompt);
    if asked.is_empty() {
        return None;
    }
    let mut all = if session.is_empty() {
        HashMap::new()
    } else {
        load_state(root)
    };
    let mut state = all.get(session).cloned().unwrap_or_default();
    if !state.page.is_empty() && state.prompt == asked && now_ms - state.at_ms <= SAME_PROMPT_MS {
        return Some(state.page);
    }
    // The prompt hook gave this prompt its page a moment ago, under the id the
    // host gives the chat; the agent's own preflight knows the chat by another
    // id. It is the same chat: nothing is said twice, and it goes on from there.
    if let Some(hooked) = all
        .iter()
        .filter(|(id, s)| {
            id.as_str() != session
                && !s.page.is_empty()
                && s.prompt == asked
                && (0..=SAME_PROMPT_MS).contains(&(now_ms - s.at_ms))
        })
        .max_by_key(|(_, s)| s.at_ms)
        .map(|(id, s)| (id.clone(), s.clone()))
    {
        if !session.is_empty() {
            let (host, hooked) = hooked;
            let mut aliases = hooked.aliases.clone();
            aliases.insert(host);
            all.insert(
                session.to_string(),
                ChatState {
                    page: String::new(),
                    aliases,
                    ..hooked
                },
            );
            save_state(root, all, now_ms);
        }
        return None;
    }
    // The ids of the chat that asks: the caller's, and the ones an earlier
    // prompt of it showed.
    state
        .aliases
        .extend(aliases.into_iter().filter(|id| id != session));
    let mut own: Vec<String> = state.aliases.iter().cloned().collect();
    if !session.is_empty() {
        own.push(session.to_string());
    }
    let mut subject = named;
    if subject.is_empty() {
        // A follow-up ("welke bestanden hadden we daarvoor aangepast?") is
        // about what the chat named before.
        if !follows(&state, &asked, now_ms) {
            return None;
        }
        subject = state.subject.clone();
        state.carried += 1;
    } else if subject != state.subject {
        state = ChatState {
            subject: subject.clone(),
            aliases: std::mem::take(&mut state.aliases),
            ..ChatState::default()
        };
    } else {
        state.carried = 0;
    }
    let mut history = history_with(pool, &subject, &own, chats).await.ok()??;
    rank_alike(&mut history, alike);
    let named = |id: &str| !id.is_empty() && elsewhere.contains(id);
    let page = if state.pages < MAX_PAGES {
        format_page_at(
            &history,
            &state.shown,
            &named,
            SUBJECT_BUDGET_CHARS,
            state.turns_next,
        )
    } else if !state.closed {
        // Enough was pushed: the rest is there for the asking.
        state.closed = true;
        let left = history
            .sessions
            .iter()
            .flat_map(|s| &s.turns)
            .filter(|t| !state.shown.contains(&format!("t:{}", t.id)))
            .count();
        (left > 0).then(|| {
            (
                format!(
                    "Earlier work on {}: {left} more turn(s) are kept and not given here. All of it: ax_history query=\"{}\"; a turn in full: ax_recall id=<turn>.",
                    label(&history),
                    history.subject.first().map_or("", String::as_str)
                ),
                Vec::new(),
            )
        })
    } else {
        None
    };
    state.at_ms = now_ms;
    state.prompt = asked;
    match &page {
        Some((text, given)) => {
            state.turns_next = given.iter().any(|g| g.starts_with("s:"));
            state.shown.extend(given.iter().cloned());
            state.page = text.clone();
            state.pages += 1;
        }
        None => state.page.clear(),
    }
    if !session.is_empty() {
        all.insert(session.to_string(), state);
        save_state(root, all, now_ms);
    }
    page.map(|(text, _)| text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_gives_names_runs_of_words_and_words() {
        let found = candidates(
            "Ga verder met spec_hierarchy en de headless-replication export, v2026.13.14",
        );
        let get = |phrase: &str| found.iter().find(|c| c.phrase == phrase).map(|c| c.written);
        assert_eq!(get("spec hierarchy"), Some(Written::Identifier));
        assert_eq!(get("headless replication"), Some(Written::Joined));
        assert_eq!(get("export"), Some(Written::Word));
        // A part of a name is no candidate by itself, a version is none at all.
        assert_eq!(get("hierarchy"), None);
        assert!(
            !found.iter().any(|c| c.phrase.contains("2026")),
            "{found:?}"
        );
        // Stop words and short words start no run.
        assert_eq!(get("verder met"), None);
        let found = candidates("pas de headless replication aan");
        assert!(found
            .iter()
            .any(|c| c.phrase == "headless replication" && c.written == Written::Words));
        // What is pasted in a fenced block is not what was asked.
        let found = candidates(
            "maak dit breder\n```html\n<div class=\"obsidian-view\">summary</div>\n```\nen korter",
        );
        assert!(
            !found
                .iter()
                .any(|c| c.phrase.contains("obsidian") || c.phrase == "summary"),
            "{found:?}"
        );
        assert!(found.iter().any(|c| c.phrase == "breder"), "{found:?}");
        // Punctuation ends a run.
        let found = candidates("fix obsidian, export later");
        assert!(
            !found.iter().any(|c| c.phrase == "obsidian export"),
            "{found:?}"
        );
    }

    #[test]
    fn a_request_asks_for_a_name_at_its_start() {
        let subject = vec!["label printer".to_string()];
        assert!(asks_for(
            "Make the label_printer print the price in two sizes",
            &subject
        ));
        // A name further down a long request is one of many.
        let mut long = String::from("Make a plan for the tills from this:\n");
        for step in 0..MAX_WORDS {
            long.push_str(&format!("Step {step}: the till opens the drawer.\n"));
        }
        long.push_str("Later: the label_printer gets a second size.");
        assert!(!asks_for(&long, &subject));
        // A notice of the host and another agent's message ask for nothing.
        assert!(!asks_for(
            "<task-notification>label_printer build done</task-notification>",
            &subject
        ));
        assert!(!asks_for(
            "Briefly inform the user about the task result and perform any follow-up actions (if needed). label_printer",
            &subject
        ));
    }

    #[test]
    fn a_link_and_a_document_give_no_names() {
        // The path of a web address is not what was asked.
        let found = candidates(
            "https://img.example.org/v2/resize:fit:900/format:webp/obsidian.png\nzet dit plaatje in de readme, zie www.example.org/profiles/someone",
        );
        assert!(
            !found
                .iter()
                .any(|c| ["format", "obsidian", "profiles", "resize"]
                    .iter()
                    .any(|w| c.phrase.contains(w))),
            "{found:?}"
        );
        assert!(found.iter().any(|c| c.phrase == "plaatje"), "{found:?}");

        // A request names its subject; the same name in a pasted document
        // is one of dozens.
        let request = "ga verder met de obsidian plugin en maak de lijst sneller";
        assert!(candidates(request).iter().any(|c| c.phrase == "obsidian"));
        let mut document = String::from("maak hier een plan voor:\n# Obsidian plugin\n");
        for part in 0..DOCUMENT_WORDS {
            document.push_str(&format!(
                "## Onderdeel {part}\nBeschrijf stapsgewijs welke bestanden veranderen.\n"
            ));
        }
        assert!(candidates(&document).is_empty());
        assert!(name_candidates(&document).is_empty());
        // What is fenced does not make a request a document.
        let fenced = format!("{request}\n```\n{document}\n```");
        assert!(candidates(&fenced).iter().any(|c| c.phrase == "obsidian"));
    }

    #[test]
    fn a_name_is_a_path_part_or_a_file_name() {
        let body = "Files: obsidian/getax/main.js, crates/ax-web/web-ui/src/pages/SpecsPage.test.ts, docs/specs/headless-replication/spec.md";
        assert!(written_as_name(body, "obsidian"));
        assert!(written_as_name(body, "getax"));
        assert!(written_as_name(body, "specspage"));
        assert!(written_as_name(body, "headless replication"));
        assert!(written_as_name(body, "main"));
        // A word of the text, or a part of a name, is not one.
        assert!(!written_as_name(body, "files"));
        assert!(!written_as_name(body, "replication"));
        assert!(!written_as_name(
            "de export is sneller. Fout/goed telt niet mee",
            "sneller"
        ));
        assert!(!written_as_name("Fout/goed telt niet mee", "goed"));
        assert!(written_as_name(
            "in docs/specs/admin-multiselect and so on",
            "admin multiselect"
        ));
        assert!(written_as_name("see `spool.rs` and the tests", "spool"));
        assert!(!written_as_name("version 2.5 of the plan.", "plan"));
    }

    #[test]
    fn a_request_is_the_body_before_its_labels() {
        let body = "maak een lijst:\n\nEerst de prijzen\n\nRequest: abc\n\nConversation: 0123456789ab\n\nOutcome: klaar";
        assert_eq!(
            turn_request("maak een lijst:", body),
            "maak een lijst:\n\nEerst de prijzen"
        );
        assert_eq!(turn_request("title", "Files: a.rs\n\nOutcome: x"), "title");
    }
}

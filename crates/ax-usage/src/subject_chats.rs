//! The chats of the session registry on a subject ([`ax_memory::subject`]).
//!
//! The kept turns are what ax's own hooks recorded. The registry also holds
//! the chats of every other agent and the ones ax imported, and for a month
//! back that is most of the history: 831 requests against 419 kept turns for
//! November, and for the months before it nearly all (recall lab, 2026-12-23).
//! This reads those chats for a subject, so a new chat gets them next to the
//! kept turns.
//!
//! A chat entry holds a subject when it holds its words next to each other,
//! however they are joined. The registry's index is a trigram one: it finds
//! a name of two or three words as it is written with a space, `-`, `_` or
//! `.` between them, and any other by its words; the entry is then read.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use ax_memory::subject::{holds, written_as_name, NameCandidate, SubjectSession, SubjectTurn};
use sqlx::SqlitePool;

/// Entries a subject's lookup reads at most, the newest first.
const MAX_ENTRIES: i64 = 400;
/// Chats a subject's history takes from the registry at most.
const MAX_CHATS: usize = 12;
/// Requests of one chat that are read to find what an answer answered.
const MAX_REQUESTS: i64 = 400;
/// Requests of one chat whose answer is looked up, the newest first.
const MAX_ANSWERS: usize = 6;
/// A name is rare in the chats when at most this share of their entries holds it …
const RARE_SHARE: f64 = 0.03;
/// … or this many, in a short history.
const RARE_MIN: i64 = 12;
/// Entries of one chat that make it a chat that worked on the name.
const WORKED_ENTRIES: usize = 3;
/// Names of a prompt that are looked up in the chats at most.
const MAX_NAMES: usize = 6;
/// A prompt recorded this long ago at most under another id is the chat that
/// asks; a prompt too short to tell apart ("ga door") only this long ago.
const SAME_CHAT_MS: i64 = 30 * 60 * 1000;
const SAME_SHORT_MS: i64 = 3 * 60 * 1000;
/// Characters kept of a request, and of the end of an answer.
const REQUEST_CHARS: usize = 600;
const ANSWER_CHARS: usize = 900;

/// Requests that are read to find the ones like a prompt, the newest first.
const MAX_LIKE_REQUESTS: i64 = 300;
/// Characters of a request that are read for how alike it is.
const LIKE_CHARS: usize = 1_200;

/// The registry of one project, to read its chats on a subject.
pub struct ChatSubjects {
    pool: SqlitePool,
    project: String,
}

/// A request a person wrote in a recorded chat ([`ChatSubjects::requests_with`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRequest {
    /// The chat's id in the registry.
    pub session: String,
    pub conversation: String,
    /// The entry of the request.
    pub entry: i64,
    pub request: String,
    pub at_ms: i64,
}

/// One chat entry that holds a subject.
struct Entry {
    id: i64,
    session: String,
    conversation: String,
    user: bool,
    body: String,
    at_ms: i64,
}

/// An entry as read: id, session, conversation, kind, body, written at (seconds).
type EntryColumns = (i64, String, String, String, String, i64);

/// The trigram query for the entries that may hold `phrase`: a name of two
/// or three words in each way it is joined (`qa_board`, `qa-board`, "qa
/// board", `qa.board`), so a short word of it ("qa") still narrows the
/// search; any other phrase by its words, each somewhere in the entry.
/// `None` when nothing of it is long enough for the index.
fn fts_names(phrase: &str) -> Option<String> {
    let words: Vec<String> = phrase.split(' ').map(|w| w.replace('"', "")).collect();
    if (2..=3).contains(&words.len()) {
        let mut forms: Vec<String> = vec![words[0].clone()];
        for word in &words[1..] {
            forms = forms
                .iter()
                .flat_map(|form| {
                    [' ', '-', '_', '.']
                        .iter()
                        .map(move |glue| format!("{form}{glue}{word}"))
                })
                .collect();
        }
        return Some(
            forms
                .iter()
                .map(|form| format!("\"{form}\""))
                .collect::<Vec<_>>()
                .join(" OR "),
        );
    }
    let long: Vec<String> = words
        .iter()
        .filter(|w| w.chars().count() >= 3)
        .map(|w| format!("\"{w}\""))
        .collect();
    (!long.is_empty()).then(|| long.join(" AND "))
}

/// The first `max` characters of `text` on one line.
fn head(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let mut out: String = line.chars().take(max).collect();
    out.push('…');
    out
}

/// The last `max` characters of `text`: where an answer says what was done.
fn tail(text: &str, max: usize) -> String {
    let text = text.trim();
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    text.chars().skip(count - max).collect()
}

/// What a user entry says, and whether a person wrote it: a summary, a
/// relay between agents or a notification is no ask.
fn spoken(body: &str) -> (String, bool) {
    let unwrapped = crate::envelope::unwrap(body);
    let text = if unwrapped.text.trim().is_empty() {
        crate::work_overview::request_text(body)
    } else {
        unwrapped.text
    };
    let text = crate::session_registry::spoken_text(&text);
    let ask =
        unwrapped.human && !text.trim().is_empty() && !crate::topic_search::is_context_entry(&text);
    (text, ask)
}

/// What a person asked in a user entry, and whether a person wrote it.
fn request_of(body: &str) -> (String, bool) {
    let (text, ask) = spoken(body);
    (head(&text, REQUEST_CHARS), ask)
}

/// What a person asked in a user entry, and whether they ask for `subject`
/// there ([`ax_memory::subject::asks_for`]): an entry that holds the name
/// further down asks for something else.
fn request_for(body: &str, subject: &[String]) -> (String, bool) {
    let (text, ask) = spoken(body);
    let asks = ask && ax_memory::subject::asks_for(&text, subject);
    (head(&text, REQUEST_CHARS), asks)
}

/// Bytes of an entry that make the entry after it its continuation: the
/// importer cuts a message at the store's limit of 8,000 bytes, on a
/// character, and writes the rest as the next entry of the same kind.
const FULL_ENTRY_BYTES: i64 = 7_997;

/// The start of a request as lower-case words, to know one prompt under two ids.
fn prompt_key(text: &str) -> String {
    let mut out = String::new();
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().flat_map(char::to_lowercase));
        if out.chars().count() >= 80 {
            break;
        }
    }
    out.chars().take(80).collect()
}

/// The agent's own id of a chat: the registry writes an imported chat as
/// `cur_<id>`, `vsc_<id>` and so on.
fn bare_id(session: &str) -> &str {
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

impl ChatSubjects {
    /// The registry of the project at `root`. `None` when it cannot be opened.
    pub async fn open(root: &Path) -> Option<Self> {
        let project = crate::context_cache::project_scope(root);
        let pool = crate::project_store::open_project_pool(Path::new(&project))
            .await
            .ok()?;
        Some(Self { pool, project })
    }

    /// The registry in `pool`, for the chats recorded under `project`.
    pub fn over(pool: SqlitePool, project: &str) -> Self {
        Self {
            pool,
            project: project.to_string(),
        }
    }

    /// How many entries of any project the index finds for `phrase`, counted
    /// up to `limit`: zero says no chat holds it.
    async fn indexed(&self, phrase: &str, limit: i64) -> i64 {
        let Some(matcher) = fts_names(phrase) else {
            return 0;
        };
        sqlx::query_scalar(
            "SELECT count(*) FROM (SELECT rowid FROM ax_durable_entry_fts
             WHERE ax_durable_entry_fts MATCH ?1 LIMIT ?2)",
        )
        .bind(matcher)
        .bind(limit)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0)
    }

    /// The person's and the agents' entries that hold `phrase`, newest first.
    async fn entries_with(&self, phrase: &str, limit: i64) -> Vec<Entry> {
        let Some(matcher) = fts_names(phrase) else {
            return Vec::new();
        };
        // CROSS JOIN keeps the entries the outer loop, found by the index's
        // hits from the newest down. With a bound LIMIT the planner otherwise
        // starts from the project's chats and sorts: 180 ms where this takes
        // 24 (the lab's registry, 8,598 entries; 2026-12-24).
        // Each entry's chat is then found by `idx_ax_durable_scope_conv`;
        // without that index every entry read all the project's chats (28 ms
        // for 300 requests, 5 with it; 12,185 entries, 2026-12-24).
        let rows: Vec<EntryColumns> = sqlx::query_as(
            "SELECT e.id, s.session, e.conversation_id, e.kind, e.body, e.created_at
             FROM ax_durable_entry e
             CROSS JOIN ax_durable_scope s ON s.conversation = e.conversation_id
             WHERE e.kind IN ('user', 'assistant') AND s.project = ?1
               AND e.id IN (SELECT rowid FROM ax_durable_entry_fts WHERE ax_durable_entry_fts MATCH ?2)
             ORDER BY e.id DESC LIMIT ?3",
        )
        .bind(&self.project)
        .bind(matcher)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .unwrap_or_default();
        rows.into_iter()
            .filter(|(_, _, _, _, body, _)| holds(body, phrase))
            .map(|(id, session, conversation, kind, body, at)| Entry {
                id,
                session,
                conversation,
                user: kind == "user",
                body,
                at_ms: at * 1000,
            })
            .collect()
    }

    /// Which of a prompt's names the chats know as a subject, when the kept
    /// turns know none: a name written as one (`label_printer`,
    /// `headless-replication`) that few entries hold, that a chat worked on
    /// and that a person asked about. A name joined by `-` or `.` must also
    /// be written as a path part or a file name there and have no part of
    /// one or two letters, as a hyphenated word is not a name ("follow-up",
    /// "in-progress": a status can be a folder too). At most three.
    ///
    /// Plain words are left to the kept turns: every prompt has many, and a
    /// lookup per word would be paid by every prompt.
    pub async fn subject_of(&self, candidates: &[NameCandidate]) -> Vec<String> {
        let names: Vec<&NameCandidate> = candidates
            .iter()
            .filter(|c| c.compound)
            .take(MAX_NAMES)
            .collect();
        if names.is_empty() {
            return Vec::new();
        }
        let total: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM ax_durable_entry e
             JOIN ax_durable_scope s ON s.conversation = e.conversation_id
             WHERE e.kind IN ('user', 'assistant') AND s.project = ?1",
        )
        .bind(&self.project)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0);
        if total < 2 {
            return Vec::new();
        }
        let most = ((total as f64 * RARE_SHARE) as i64).max(RARE_MIN);
        let mut subject: Vec<String> = Vec::new();
        for name in names {
            if subject.contains(&name.phrase)
                || (!name.identifier && name.phrase.split(' ').any(|w| w.chars().count() < 3))
            {
                continue;
            }
            // Most names of a prompt are in no chat: the index says so
            // without an entry being read.
            if self.indexed(&name.phrase, 2).await < 2 {
                continue;
            }
            let entries = self.entries_with(&name.phrase, most + 1).await;
            let count = entries.len() as i64;
            if count < 2 || count > most {
                continue;
            }
            let mut per: HashMap<&str, usize> = HashMap::new();
            for e in &entries {
                *per.entry(e.session.as_str()).or_default() += 1;
            }
            if per.values().max().copied().unwrap_or(0) < WORKED_ENTRIES {
                continue;
            }
            if !entries.iter().any(|e| e.user && request_of(&e.body).1) {
                continue;
            }
            if !name.identifier
                && entries
                    .iter()
                    .filter(|e| written_as_name(&e.body, &name.phrase))
                    .take(2)
                    .count()
                    < 2
            {
                continue;
            }
            subject.push(name.phrase.clone());
            if subject.len() == 3 {
                break;
            }
        }
        subject
    }

    /// The other ids the registry has for the chat that asks `prompt` now:
    /// the sessions that recorded this very prompt in the last half hour. A
    /// host's hook records a prompt under the host's id before the agent asks
    /// ax about it under ax's own id, and an importer files the chat under a
    /// third; without this the chat's own turns come back as earlier work of
    /// another session (real-prompt replay, 2026-12-23).
    pub async fn same_chat(&self, prompt: &str, now_ms: i64) -> Vec<String> {
        let asked = prompt_key(&crate::session_registry::spoken_text(prompt));
        if asked.is_empty() {
            return Vec::new();
        }
        // A short prompt ("ga door") is the same one only when all of it is,
        // moments ago; a longer one by its start.
        let short = asked.chars().count() < 20;
        let since = now_ms - if short { SAME_SHORT_MS } else { SAME_CHAT_MS };
        let same = |recorded: &str| {
            let key = prompt_key(recorded);
            if short {
                key == asked
            } else {
                key.chars().count() >= 20 && (key.starts_with(&asked) || asked.starts_with(&key))
            }
        };
        let mut ids: Vec<String> = Vec::new();
        let turns: Vec<(String, String)> = sqlx::query_as(
            "SELECT session_id, prompt_summary FROM ax_session_turn
             WHERE project_id = ?1 AND started_at_ms >= ?2 AND started_at_ms <= ?3
             ORDER BY started_at_ms DESC LIMIT 200",
        )
        .bind(&self.project)
        .bind(since)
        .bind(now_ms)
        .fetch_all(&self.pool)
        .await
        .unwrap_or_default();
        for (session, summary) in turns {
            if same(&crate::session_registry::spoken_text(&summary)) && !ids.contains(&session) {
                ids.push(session);
            }
        }
        let entries: Vec<(String, String)> = sqlx::query_as(
            "SELECT s.session, substr(e.body, 1, 6000) FROM ax_durable_entry e
             JOIN ax_durable_scope s ON s.conversation = e.conversation_id
             WHERE e.kind = 'user' AND s.project = ?1 AND e.created_at >= ?2 AND e.created_at <= ?3
             ORDER BY e.id DESC LIMIT 200",
        )
        .bind(&self.project)
        .bind(since.div_euclid(1000))
        .bind(now_ms.div_euclid(1000) + 1)
        .fetch_all(&self.pool)
        .await
        .unwrap_or_default();
        for (session, body) in entries {
            if same(&request_of(&body).0) && !ids.contains(&session) {
                ids.push(session);
            }
        }
        ids
    }

    /// The chats that hold `subject` (phrases as
    /// [`ax_memory::subject::subject_of`] gives them), without `own`, the
    /// chat that asks under each of its ids: per chat the requests that hold it and the requests
    /// whose answer does, each with the end of its answer. The chats with
    /// the most on it first, twelve at most; whether one worked on it or
    /// names it in passing is [`SubjectSession::worked`].
    pub async fn sessions_on(&self, subject: &[String], own: &[String]) -> Vec<SubjectSession> {
        let is_own = |session: &str| {
            own.iter()
                .any(|id| id == session || bare_id(id) == bare_id(session))
        };
        let mut by_chat: BTreeMap<String, BTreeMap<i64, Entry>> = BTreeMap::new();
        for phrase in subject {
            for entry in self.entries_with(phrase, MAX_ENTRIES).await {
                if !is_own(&entry.session) {
                    by_chat
                        .entry(entry.session.clone())
                        .or_default()
                        .entry(entry.id)
                        .or_insert(entry);
                }
            }
        }
        let mut chats: Vec<(String, Vec<Entry>)> = by_chat
            .into_iter()
            .map(|(session, entries)| (session, entries.into_values().collect::<Vec<_>>()))
            .collect();
        chats.sort_by_key(|(_, entries)| {
            std::cmp::Reverse((
                entries.len(),
                entries.iter().map(|e| e.at_ms).max().unwrap_or(0),
            ))
        });
        chats.truncate(MAX_CHATS);
        let mut out = Vec::new();
        for (session, entries) in chats {
            let Some(conversation) = entries.first().map(|e| e.conversation.clone()) else {
                continue;
            };
            // The chat's requests, to know which one an answer answered. A
            // long message is stored as entries one after the other: the
            // first is the request, the others are the rest of it. Each of
            // those was a request of its own, so the end of a pasted plan
            // was what the person "asked" (first prompts, 2026-12-23).
            let user_entries: Vec<(i64, String, i64, bool)> = sqlx::query_as(
                "SELECT e.id, substr(e.body, 1, 6000), e.created_at,
                        COALESCE((SELECT p.kind = 'user' AND length(CAST(p.body AS BLOB)) >= ?3
                                  FROM ax_durable_entry p
                                  WHERE p.conversation_id = e.conversation_id AND p.id < e.id
                                  ORDER BY p.id DESC LIMIT 1), 0)
                 FROM ax_durable_entry e
                 WHERE e.conversation_id = ?1 AND e.kind = 'user' ORDER BY e.id LIMIT ?2",
            )
            .bind(&conversation)
            .bind(MAX_REQUESTS)
            .bind(FULL_ENTRY_BYTES)
            .fetch_all(&self.pool)
            .await
            .unwrap_or_default();
            let requests: Vec<(i64, String, i64)> = user_entries
                .into_iter()
                .filter(|(_, _, _, continues)| !continues)
                .map(|(id, body, at, _)| (id, body, at))
                .collect();
            let began = requests
                .iter()
                .map(|(_, body, _)| request_of(body))
                .find(|(_, ask)| *ask)
                .map(|(text, _)| text)
                .unwrap_or_default();
            let mut turns: BTreeMap<i64, SubjectTurn> = BTreeMap::new();
            // The end of an answer that holds the subject, for a turn whose
            // own last answer is not looked up below.
            let mut naming: HashMap<i64, String> = HashMap::new();
            for entry in &entries {
                if entry.user && requests.iter().any(|(id, _, _)| *id == entry.id) {
                    let (request, asked) = request_for(&entry.body, subject);
                    let turn = turns.entry(entry.id).or_insert_with(|| SubjectTurn {
                        id: format!("{session}#{}", entry.id),
                        at_ms: entry.at_ms,
                        request: String::new(),
                        outcome: String::new(),
                        files: Vec::new(),
                        asked: false,
                    });
                    turn.request = request;
                    turn.asked = asked;
                    continue;
                }
                // An answer belongs to the request before it, and so does
                // the rest of a long message.
                let Some((id, body, at)) = requests.iter().rev().find(|(id, _, _)| *id < entry.id)
                else {
                    continue;
                };
                turns.entry(*id).or_insert_with(|| SubjectTurn {
                    id: format!("{session}#{id}"),
                    at_ms: at * 1000,
                    request: request_of(body).0,
                    outcome: String::new(),
                    files: Vec::new(),
                    asked: false,
                });
                if !entry.user {
                    naming.insert(*id, tail(&entry.body, ANSWER_CHARS));
                }
            }
            // How each turn ended: the last answer before the next request,
            // whether or not it names the subject (an agent says more than
            // one thing in a turn, and the last is where it stood). Of the
            // newest turns; an older one keeps the answer that named it.
            let mut looked = 0;
            for (id, turn) in turns.iter_mut().rev() {
                if looked == MAX_ANSWERS {
                    if let Some(answer) = naming.remove(id) {
                        turn.outcome = answer;
                    }
                    continue;
                }
                looked += 1;
                let next = requests
                    .iter()
                    .map(|(next, _, _)| *next)
                    .find(|next| next > id)
                    .unwrap_or(i64::MAX);
                let answer: Option<String> = sqlx::query_scalar(
                    "SELECT substr(body, -?4) FROM ax_durable_entry
                     WHERE conversation_id = ?1 AND kind = 'assistant' AND id > ?2 AND id < ?3
                     ORDER BY id DESC LIMIT 1",
                )
                .bind(&conversation)
                .bind(*id)
                .bind(next)
                .bind(ANSWER_CHARS as i64)
                .fetch_optional(&self.pool)
                .await
                .unwrap_or_default();
                if let Some(answer) = answer.or_else(|| naming.remove(id)) {
                    turn.outcome = answer.trim().to_string();
                }
            }
            let turns: Vec<SubjectTurn> = turns.into_values().collect();
            if turns.is_empty() {
                continue;
            }
            out.push(SubjectSession {
                key: session.clone(),
                session,
                began,
                turns,
                chat: true,
                alike: None,
            });
        }
        out
    }
    /// The requests a person wrote in the project's chats that hold a word
    /// starting with one of `words`, the newest first, without `own`, the chat
    /// that asks under each of its ids. For [`ax_memory::asked`]: it weighs
    /// how alike each is to the prompt. The index finds a word wherever it
    /// stands in another; the caller reads the request. The rest of a long
    /// message is no request of its own.
    pub async fn requests_with(&self, words: &[String], own: &[String]) -> Vec<ChatRequest> {
        let is_own = |session: &str| {
            own.iter()
                .any(|id| id == session || bare_id(id) == bare_id(session))
        };
        let matcher = words
            .iter()
            .map(|w| w.replace('"', ""))
            .filter(|w| w.chars().count() >= 3)
            .map(|w| format!("\"{w}\""))
            .collect::<Vec<_>>()
            .join(" OR ");
        if matcher.is_empty() {
            return Vec::new();
        }
        // CROSS JOIN: see `entries_with`.
        let rows: Vec<(i64, String, String, String, i64)> = sqlx::query_as(
            "SELECT e.id, s.session, e.conversation_id, substr(e.body, 1, 2000), e.created_at
             FROM ax_durable_entry e
             CROSS JOIN ax_durable_scope s ON s.conversation = e.conversation_id
             WHERE e.kind = 'user' AND s.project = ?1
               AND e.id IN (SELECT rowid FROM ax_durable_entry_fts WHERE ax_durable_entry_fts MATCH ?2)
               AND NOT COALESCE((SELECT p.kind = 'user' AND length(CAST(p.body AS BLOB)) >= ?4
                                 FROM ax_durable_entry p
                                 WHERE p.conversation_id = e.conversation_id AND p.id < e.id
                                 ORDER BY p.id DESC LIMIT 1), 0)
             ORDER BY e.id DESC LIMIT ?3",
        )
        .bind(&self.project)
        .bind(matcher)
        .bind(MAX_LIKE_REQUESTS)
        .bind(FULL_ENTRY_BYTES)
        .fetch_all(&self.pool)
        .await
        .unwrap_or_default();
        rows.into_iter()
            .filter(|(_, session, _, _, _)| !is_own(session))
            .filter_map(|(entry, session, conversation, body, at)| {
                let (request, ask) = spoken(&body);
                ask.then(|| ChatRequest {
                    session,
                    conversation,
                    entry,
                    request: head(&request, LIKE_CHARS),
                    at_ms: at * 1000,
                })
            })
            .collect()
    }

    /// How the turn of `request` ended: the end of the last answer before the
    /// chat's next request. Empty when the chat holds no answer to it.
    pub async fn answer_to(&self, request: &ChatRequest) -> String {
        let answer: Option<String> = sqlx::query_scalar(
            "SELECT substr(body, -?3) FROM ax_durable_entry
             WHERE conversation_id = ?1 AND kind = 'assistant' AND id > ?2
               AND id < COALESCE((SELECT min(id) FROM ax_durable_entry
                                  WHERE conversation_id = ?1 AND kind = 'user' AND id > ?2),
                                 9223372036854775807)
             ORDER BY id DESC LIMIT 1",
        )
        .bind(&request.conversation)
        .bind(request.entry)
        .bind(ANSWER_CHARS as i64)
        .fetch_optional(&self.pool)
        .await
        .unwrap_or_default();
        answer.unwrap_or_default().trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "/work/shop";
    const DAY: i64 = 86_400_000;

    async fn registry() -> (tempfile::TempDir, ChatSubjects) {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        (dir, ChatSubjects::over(pool, PROJECT))
    }

    async fn say(chats: &ChatSubjects, chat: &str, kind: &str, body: &str, at_ms: i64) {
        crate::durable::append_entry_at(&chats.pool, chat, kind, body, at_ms)
            .await
            .unwrap();
        sqlx::query(
            "INSERT OR IGNORE INTO ax_durable_scope (project, session, conversation) VALUES (?, ?, ?)",
        )
        .bind(PROJECT)
        .bind(format!("cur_{chat}"))
        .bind(chat)
        .execute(&chats.pool)
        .await
        .unwrap();
    }

    /// Forty chats of other work, so a name of two chats is rare.
    async fn other_work(chats: &ChatSubjects, start: i64) {
        for i in 0..40 {
            let chat = format!("other-{i}");
            say(
                chats,
                &chat,
                "user",
                "Make the list of orders sort by date",
                start + i * 1_000,
            )
            .await;
            say(
                chats,
                &chat,
                "assistant",
                "The list sorts by date now. The test of the order page passes.",
                start + i * 1_000 + 500,
            )
            .await;
        }
    }

    /// A long message is stored as entries one after the other, and a host
    /// writes notices as user entries: neither is a request that asks for a
    /// name it holds.
    #[tokio::test]
    async fn the_rest_of_a_long_message_and_a_notice_ask_for_nothing() {
        let (_dir, chats) = registry().await;
        let t0 = 1_760_000_000_000;
        other_work(&chats, t0).await;
        // A pasted plan of 8,300 bytes: the importer cuts it at 8,000.
        let mut plan = String::from("Make a plan for the tills from this:\n");
        while plan.len() < 8_000 {
            plan.push_str("The till prints a receipt and opens the drawer.\n");
        }
        plan.truncate(8_000);
        say(&chats, "plan", "user", &plan, t0 + DAY).await;
        say(
            &chats,
            "plan",
            "user",
            "The drawer stays shut on a refund.\nLater: the label_printer gets a second size.",
            t0 + DAY,
        )
        .await;
        say(
            &chats,
            "plan",
            "assistant",
            "The plan has four steps. The first is the receipt.",
            t0 + DAY + 60_000,
        )
        .await;
        // A notice of the host that names it.
        say(
            &chats,
            "plan",
            "user",
            "Briefly inform the user about the task result and perform any follow-up actions (if needed). Task: label_printer build",
            t0 + DAY + 120_000,
        )
        .await;
        say(
            &chats,
            "plan",
            "assistant",
            "The build of the driver passed.",
            t0 + DAY + 180_000,
        )
        .await;
        // A chat that asks for it.
        say(
            &chats,
            "sizes",
            "user",
            "Make the label_printer print the price in two sizes",
            t0 + 2 * DAY,
        )
        .await;
        say(
            &chats,
            "sizes",
            "assistant",
            "Both sizes print.",
            t0 + 2 * DAY + 60_000,
        )
        .await;

        let found = chats.sessions_on(&["label printer".to_string()], &[]).await;
        let plan = found
            .iter()
            .find(|c| c.key == "cur_plan")
            .unwrap_or_else(|| panic!("{found:#?}"));
        // The rest of the plan belongs to the request that began it; the
        // notice is a turn the person did not ask.
        assert_eq!(plan.turns.len(), 2, "{plan:#?}");
        assert!(plan.turns[0]
            .request
            .starts_with("Make a plan for the tills from this:"));
        assert!(plan.turns.iter().all(|t| !t.asked), "{plan:#?}");
        assert_eq!(plan.began, "");
        let sizes = found.iter().find(|c| c.key == "cur_sizes").unwrap();
        assert!(sizes.worked());
    }

    #[tokio::test]
    async fn a_chat_that_worked_on_a_subject_is_given_with_its_requests_and_answers() {
        let (_dir, chats) = registry().await;
        let t0 = 1_760_000_000_000;
        other_work(&chats, t0).await;
        // A chat of another agent, imported: two requests on the label printer.
        say(
            &chats,
            "labels",
            "user",
            "Start with the plan for the tills",
            t0 + DAY,
        )
        .await;
        say(
            &chats,
            "labels",
            "user",
            "Make the label_printer print the price in two sizes",
            t0 + DAY + 60_000,
        )
        .await;
        say(
            &chats,
            "labels",
            "assistant",
            "Both sizes print. Open: the small size cuts off prices above 999.",
            t0 + DAY + 120_000,
        )
        .await;
        say(
            &chats,
            "labels",
            "user",
            "And add a test for it",
            t0 + DAY + 180_000,
        )
        .await;
        say(
            &chats,
            "labels",
            "assistant",
            "A test in drivers/label_printer/sizes.rs covers both sizes and passes.",
            t0 + DAY + 240_000,
        )
        .await;
        // A chat that names it once, in an answer: a mention.
        say(
            &chats,
            "tills",
            "user",
            "Why is the till slow?",
            t0 + 2 * DAY,
        )
        .await;
        say(
            &chats,
            "tills",
            "assistant",
            "The till waits for the label printer driver to answer.",
            t0 + 2 * DAY + 1_000,
        )
        .await;
        // A chat of another project is not this project's history.
        crate::durable::append_entry_at(
            &chats.pool,
            "elsewhere",
            "user",
            "Port the label_printer to the other shop",
            t0 + 3 * DAY,
        )
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO ax_durable_scope (project, session, conversation) VALUES ('/work/other', 'cur_elsewhere', 'elsewhere')",
        )
        .execute(&chats.pool)
        .await
        .unwrap();

        let found = chats.sessions_on(&["label printer".to_string()], &[]).await;
        assert_eq!(found.len(), 2, "{found:#?}");
        let labels = &found[0];
        assert_eq!(labels.key, "cur_labels");
        assert!(labels.chat);
        assert_eq!(labels.began, "Start with the plan for the tills");
        assert_eq!(labels.turns.len(), 2, "{labels:#?}");
        // The request that names it, with the end of its answer.
        assert!(labels.turns[0].asked);
        assert_eq!(
            labels.turns[0].request,
            "Make the label_printer print the price in two sizes"
        );
        assert!(labels.turns[0]
            .outcome
            .ends_with("cuts off prices above 999."));
        // An answer that names it belongs to the request before it.
        assert!(!labels.turns[1].asked);
        assert_eq!(labels.turns[1].request, "And add a test for it");
        assert!(labels.turns[1].outcome.contains("label_printer/sizes.rs"));
        assert!(labels.worked());
        // One answer that names it in passing: its request did not ask for it.
        let tills = &found[1];
        assert_eq!(tills.key, "cur_tills");
        assert_eq!(tills.turns.len(), 1);
        assert!(!tills.turns[0].asked);
        assert!(!tills.worked());
        // The chat that asks is left out.
        let others = chats
            .sessions_on(&["label printer".to_string()], &["cur_labels".to_string()])
            .await;
        assert_eq!(others.len(), 1);
        // The chat that asks: the session that recorded this very prompt a
        // moment ago, under whatever id.
        let now = t0 + 4 * DAY;
        say(
            &chats,
            "host-chat-0001",
            "user",
            "Make the label_printer print the barcode too, and test it",
            now - 5_000,
        )
        .await;
        assert_eq!(
            chats
                .same_chat(
                    "Make the label_printer print the barcode too, and test it",
                    now
                )
                .await,
            vec!["cur_host-chat-0001".to_string()]
        );
        // Not a prompt of an hour ago, and not another prompt.
        assert!(chats
            .same_chat(
                "Make the label_printer print the barcode too, and test it",
                now + 3_600_000
            )
            .await
            .is_empty());
        assert!(chats
            .same_chat("Make the label_printer print the price in three sizes", now)
            .await
            .is_empty());
        // A short prompt only when all of it is the same, moments ago.
        say(&chats, "host-chat-0002", "user", "ga door", now - 5_000).await;
        assert_eq!(
            chats.same_chat("Ga door.", now).await,
            vec!["cur_host-chat-0002".to_string()]
        );
        assert!(chats
            .same_chat("ga door met de tests", now)
            .await
            .is_empty());
        assert!(chats.same_chat("ga door", now + 600_000).await.is_empty());

        // The host knows a chat by its own id, the registry by `cur_<id>`:
        // under either id it is the chat that asks.
        let keys = |found: Vec<SubjectSession>| -> Vec<String> {
            found.into_iter().map(|s| s.key).collect()
        };
        let subject = ["label printer".to_string()];
        assert!(keys(chats.sessions_on(&subject, &[]).await)
            .contains(&"cur_host-chat-0001".to_string()));
        for own in [
            "host-chat-0001",
            "cur_host-chat-0001",
            "curide_host-chat-0001",
        ] {
            assert!(
                !keys(chats.sessions_on(&subject, &[own.to_string()]).await)
                    .contains(&"cur_host-chat-0001".to_string()),
                "{own}"
            );
        }
    }

    #[test]
    fn a_name_is_searched_as_it_is_written() {
        assert_eq!(
            fts_names("qa board").unwrap(),
            "\"qa board\" OR \"qa-board\" OR \"qa_board\" OR \"qa.board\""
        );
        assert_eq!(fts_names("a b c").unwrap().matches(" OR ").count(), 15);
        assert_eq!(fts_names("obsidian").unwrap(), "\"obsidian\"");
        assert_eq!(
            fts_names("db contention and preflight latency").unwrap(),
            "\"contention\" AND \"and\" AND \"preflight\" AND \"latency\""
        );
        assert_eq!(fts_names("ab"), None);
    }

    #[tokio::test]
    async fn a_name_only_the_chats_know_is_a_subject() {
        let (_dir, chats) = registry().await;
        let t0 = 1_760_000_000_000;
        other_work(&chats, t0).await;
        for (i, body) in [
            "Make the label_printer print the price in two sizes",
            "The label_printer must also print the shelf code",
            "Why does label_printer skip the last line?",
        ]
        .iter()
        .enumerate()
        {
            say(&chats, "labels", "user", body, t0 + DAY + i as i64 * 60_000).await;
        }
        // A hyphenated word many chats use is no name; one written as a
        // folder is.
        for i in 0..3 {
            say(
                &chats,
                "sync",
                "user",
                "Do a follow-up on the stock-sync of last night",
                t0 + 2 * DAY + i * 60_000,
            )
            .await;
            say(
                &chats,
                "sync",
                "assistant",
                "The follow-up is in jobs/stock-sync/nightly.rs.",
                t0 + 2 * DAY + i * 60_000 + 500,
            )
            .await;
        }
        let names = |prompt: &str| ax_memory::subject::name_candidates(prompt);
        assert_eq!(
            chats
                .subject_of(&names("ga verder met label_printer"))
                .await,
            vec!["label printer".to_string()]
        );
        assert_eq!(
            chats
                .subject_of(&names("er zit een fout in stock-sync"))
                .await,
            vec!["stock sync".to_string()]
        );
        // "follow-up" is written as no path or file anywhere.
        assert!(chats
            .subject_of(&names("doe een follow-up"))
            .await
            .is_empty());
        // A status that is a folder too is no name: one of its parts is a
        // word of two letters.
        for i in 0..3 {
            say(
                &chats,
                "plans",
                "user",
                "Move the plan to in-progress",
                t0 + 3 * DAY + i * 60_000,
            )
            .await;
            say(
                &chats,
                "plans",
                "assistant",
                "It is in docs/plans/in-progress/tills.md now.",
                t0 + 3 * DAY + i * 60_000 + 500,
            )
            .await;
        }
        assert!(chats
            .subject_of(&names("wat is er nog in-progress?"))
            .await
            .is_empty());
        // A plain word is left to the kept turns; an unknown name is none.
        assert!(chats
            .subject_of(&names("sorteer de orders"))
            .await
            .is_empty());
        assert!(chats
            .subject_of(&names("ga verder met price_tags"))
            .await
            .is_empty());
    }

    #[tokio::test]
    async fn the_requests_with_a_word_are_read_with_how_their_turn_ended() {
        let (_dir, chats) = registry().await;
        let t0 = 1_780_000_000_000;
        other_work(&chats, t0).await;
        say(
            &chats,
            "tills",
            "user",
            "De kassabon mist de korting op de laatste regel",
            t0 + DAY,
        )
        .await;
        say(
            &chats,
            "tills",
            "assistant",
            "Ik kijk in de bon.",
            t0 + DAY + 100,
        )
        .await;
        say(
            &chats,
            "tills",
            "assistant",
            "De korting staat nu op elke regel van de kassabon.",
            t0 + DAY + 200,
        )
        .await;
        say(&chats, "tills", "user", "En op de pakbon?", t0 + DAY + 300).await;
        say(
            &chats,
            "tills",
            "assistant",
            "Op de pakbon stond hij al.",
            t0 + DAY + 400,
        )
        .await;
        // A word is found at the start of its other forms too.
        let found = chats.requests_with(&["kassabon".to_string()], &[]).await;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].session, "cur_tills");
        assert!(found[0].request.starts_with("De kassabon mist"));
        // The end of the turn: the last answer before the next request.
        assert_eq!(
            chats.answer_to(&found[0]).await,
            "De korting staat nu op elke regel van de kassabon."
        );
        let found = chats.requests_with(&["pakbon".to_string()], &[]).await;
        assert_eq!(
            chats.answer_to(&found[0]).await,
            "Op de pakbon stond hij al."
        );
        // The chat that asks is left out; so is a word too short for the index.
        assert!(chats
            .requests_with(&["kassabon".to_string()], &["cur_tills".to_string()])
            .await
            .is_empty());
        assert!(chats
            .requests_with(&["de".to_string()], &[])
            .await
            .is_empty());
    }
}

//! Turn history: related past turns for preflight and "when did I change X" (docs/specs/turn-memory-outcomes.md).

use std::collections::BTreeSet;
use std::path::Path;

use serde::Serialize;
use sqlx::SqlitePool;

use ax_utils::errors::{AxError, DatabaseError};

use crate::turns::{request_id_from_body, turn_outcome, OUTCOME_MARKER, TURN_KIND};
use crate::types::MemoryRow;

/// A `ax_history` query: a file path, symbol name, or free text.
#[derive(Debug, Clone, Default)]
pub struct HistoryQuery {
    pub query: String,
    pub since_ms: Option<i64>,
    /// Only entries at or before this moment.
    pub until_ms: Option<i64>,
    pub limit: usize,
    /// When true, include the permanent archive (demoted turns, graph diffs, activity).
    pub archive: bool,
}

/// One dated action: an agent turn or a git commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub at_ms: i64,
    /// `turn` or `commit`.
    pub kind: String,
    /// Memory id for a turn, short hash for a commit.
    pub id: String,
    pub title: String,
    pub outcome: Option<String>,
    pub files: Vec<String>,
    pub commits: Vec<String>,
    /// Commits made after the turn ended, before a later turn changed the same files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commits_after: Vec<String>,
    /// Agent request id (`generation_id`) when the turn stored one.
    pub request_id: Option<String>,
}

/// A prompt-matched turn must share this many significant words with the prompt.
const MIN_SHARED_WORDS: usize = 2;
const MIN_WORD_CHARS: usize = 4;
const RECALL_CANDIDATES: usize = 40;
/// How far back a lookup with an end date reads before that date is applied.
const UNTIL_FETCH: usize = 200;
const BLOCK_OUTCOME_CHARS: usize = 800;
const BLOCK_FILES: usize = 6;
const LISTING_FILES: usize = 10;

const STOP_WORDS: &[&str] = &[
    "about", "after", "again", "also", "alle", "alles", "been", "before", "could", "commits",
    "deze", "does", "done", "even", "files", "from", "gewoon", "have", "hebben", "into", "just",
    "like", "maar", "make", "moet", "more", "naar", "need", "nog", "omdat", "outcome", "please",
    "should", "some", "than", "that", "their", "them", "then", "there", "they", "this", "waar",
    "wanneer", "want", "welke", "what", "when", "where", "which", "will", "with", "wordt",
    "worden", "would", "zijn", "zodat",
];

const HISTORY_PHRASES: &[&str] = &[
    "wanneer heb ik",
    "wanneer hebben we",
    "wanneer is",
    "wat heb ik aangepast",
    "wat heb ik veranderd",
    "wat heb ik gewijzigd",
    "when did i",
    "when did we",
    "what did i change",
    "what did we change",
    "wat heb ik gedaan",
    "wat hebben we gedaan",
    "what did i do",
    "what did we do",
    "what have i done",
];

fn db_err(e: impl std::fmt::Display) -> AxError {
    AxError::Database(DatabaseError::new(e.to_string()))
}

fn significant_words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= MIN_WORD_CHARS && !STOP_WORDS.contains(&w.as_str()))
        .collect()
}

fn shared_words(words: &BTreeSet<String>, row: &MemoryRow) -> usize {
    let own = significant_words(&format!("{} {}", row.title, row.body));
    words.intersection(&own).count()
}

/// Ids of turn memories that `recall` returns for `text`, at most `limit`.
async fn recalled_turn_ids(
    pool: &SqlitePool,
    text: &str,
    limit: usize,
) -> Result<Vec<String>, AxError> {
    Ok(crate::store::recall_turns(pool, text, limit)
        .await?
        .into_iter()
        .filter(|m| m.memory.kind == TURN_KIND)
        .map(|m| m.memory.id)
        .collect())
}

/// Past turns related to the current work: they changed one of `files`, or match `prompt`.
pub async fn related_turns(
    pool: &SqlitePool,
    prompt: &str,
    files: &[String],
    limit: usize,
) -> Result<Vec<MemoryRow>, AxError> {
    let words = significant_words(prompt);
    let recalled = if words.len() >= MIN_SHARED_WORDS {
        recalled_turn_ids(pool, prompt, RECALL_CANDIDATES).await?
    } else {
        Vec::new()
    };
    // Only recalled rows can fail the word rule, so `limit + recalled` candidates always suffice.
    let candidates = limit.saturating_add(recalled.len());
    let rows =
        crate::store::matching_turn_rows(pool, None, &recalled, files, None, candidates).await?;
    Ok(rows
        .into_iter()
        .filter(|row| {
            row.files.iter().any(|f| files.contains(f))
                || (recalled.contains(&row.id) && shared_words(&words, row) >= MIN_SHARED_WORDS)
        })
        .take(limit)
        .collect())
}

/// Recent turns, then any older turns related to this prompt or these files.
/// Recent turns are always included so the next session can continue without
/// re-reading the code.
pub async fn continuation_turns(
    pool: &SqlitePool,
    prompt: &str,
    files: &[String],
    recent_limit: usize,
    related_limit: usize,
) -> Result<Vec<MemoryRow>, AxError> {
    let mut rows = crate::store::recent_turn_rows(pool, recent_limit).await?;
    let mut seen: BTreeSet<String> = rows.iter().map(|row| row.id.clone()).collect();
    for row in related_turns(pool, prompt, files, related_limit).await? {
        if seen.insert(row.id.clone()) {
            rows.push(row);
        }
    }
    Ok(rows)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

/// The chat a turn body names on its `Chat: <id>, turn <n>` line (hook turns).
pub fn chat_of_body(body: &str) -> Option<&str> {
    body.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("Chat: ")?;
        let id = rest.split([',', ' ']).next()?.trim();
        (!id.is_empty()).then_some(id)
    })
}

fn block_entry(row: &MemoryRow, chat: Option<&str>) -> String {
    let mut line = format!("- {} {}", format_when(row.created_at), one_line(&row.title));
    if let Some(chat) = chat.or_else(|| chat_of_body(&row.body)) {
        line.push_str(&format!(". Chat: {chat}"));
    }
    if let Some(id) = request_id_from_body(&row.body) {
        line.push_str(&format!(". Request: {id}"));
    }
    if let Some(outcome) = turn_outcome(&row.body) {
        line.push_str(&format!(
            ". Outcome: {}",
            clip(&one_line(outcome), BLOCK_OUTCOME_CHARS)
        ));
    }
    if !row.files.is_empty() {
        let shown: Vec<&str> = row
            .files
            .iter()
            .take(BLOCK_FILES)
            .map(String::as_str)
            .collect();
        line.push_str(&format!(". Files: {}", shown.join(", ")));
    }
    line.push('\n');
    line
}

/// `<ax_turn_history>` block for preflight; empty when there are no rows.
pub fn format_turn_history_block(rows: &[MemoryRow], max_chars: usize) -> String {
    format_turn_history_block_with_chats(rows, &std::collections::HashMap::new(), max_chars)
}

/// [`format_turn_history_block`] with each turn's chat (memory id → session
/// id, from `memories.session_id`), so every entry names the chat it came
/// from (`Chat: <id>`) and the agent can read it with `ax_history
/// fromSession=<id>` without searching again.
pub fn format_turn_history_block_with_chats(
    rows: &[MemoryRow],
    chats: &std::collections::HashMap<String, String>,
    max_chars: usize,
) -> String {
    const OPEN: &str =
        "<ax_turn_history>Recent agent turns, newest first. Continue from this record instead of re-reading the code. Call ax_history (fromSession=<Chat>) for the full turn.\n";
    const CLOSE: &str = "</ax_turn_history>";
    let mut block = OPEN.to_string();
    let mut entries = 0;
    for row in rows {
        let entry = block_entry(row, chats.get(&row.id).map(String::as_str));
        let len = block.chars().count() + entry.chars().count() + CLOSE.chars().count();
        if len > max_chars {
            break;
        }
        block.push_str(&entry);
        entries += 1;
    }
    if entries == 0 {
        return String::new();
    }
    block.push_str(CLOSE);
    block
}

/// Whether the prompt asks when something was changed.
pub fn is_history_question(prompt: &str) -> bool {
    let lower = prompt.to_lowercase();
    if HISTORY_PHRASES.iter().any(|p| lower.contains(p)) {
        return true;
    }
    // "wat heb ik vorige week gedaan": a period with only words that frame it.
    // "Wat heb ik je gisterochtend gevraagd over …": a period and a verb of what was
    // asked, said or decided then.
    let now = chrono::Utc::now().timestamp_millis();
    period_in_question(&lower, now).is_some_and(|(_, rest)| {
        is_period_only(&rest) || {
            let words: Vec<&str> = rest.split(|c: char| !c.is_alphanumeric()).collect();
            PAST_VERBS.iter().any(|v| words.contains(v))
        }
    })
}

/// Verbs of what was asked, said, decided or done: with a named period, a question
/// about that time.
const PAST_VERBS: &[&str] = &[
    "gevraagd",
    "vroeg",
    "gezegd",
    "zei",
    "besloten",
    "besloot",
    "afgesproken",
    "gedaan",
    "gewerkt",
    "gemaakt",
    "gebouwd",
    "gemerged",
    "gemerget",
    "aangepast",
    "veranderd",
    "gewijzigd",
    "opgeleverd",
    "asked",
    "said",
    "told",
    "decided",
    "agreed",
    "did",
    "built",
    "merged",
    "changed",
    "worked",
    "shipped",
];

fn looks_like_path(query: &str) -> bool {
    !query.contains(char::is_whitespace) && (query.contains('/') || query.contains('.'))
}

/// Indexed files the query names: an exact or trailing path match, or the file of a symbol.
async fn resolve_paths(pool: &SqlitePool, query: &str) -> Result<Vec<String>, AxError> {
    // No path or symbol is this long; a long question names none, and SQLite
    // refuses a LIKE pattern over 50,000 bytes.
    if query.len() > 4_096 {
        return Ok(Vec::new());
    }
    let suffix = crate::store::path_suffix_pattern(query);
    let mut paths: Vec<String> = sqlx::query_scalar(
        "SELECT path FROM files WHERE path = ? OR path LIKE ? ESCAPE '\\' ORDER BY path LIMIT 20",
    )
    .bind(query)
    .bind(suffix)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    if paths.is_empty() && !query.contains(char::is_whitespace) {
        paths = sqlx::query_scalar(
            "SELECT DISTINCT file_path FROM nodes WHERE name = ? ORDER BY file_path LIMIT 20",
        )
        .bind(query)
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    }
    Ok(paths)
}

fn turn_commits(body: &str) -> Vec<String> {
    let before_outcome = body.split(OUTCOME_MARKER).next().unwrap_or("");
    let Some((_, section)) = before_outcome.split_once("\n\nCommits:") else {
        return Vec::new();
    };
    section
        .lines()
        .filter_map(|l| l.strip_prefix("- "))
        .map(str::to_string)
        .collect()
}

fn turn_entry(row: &MemoryRow) -> HistoryEntry {
    HistoryEntry {
        at_ms: row.created_at,
        kind: TURN_KIND.to_string(),
        id: row.id.clone(),
        title: row.title.clone(),
        outcome: turn_outcome(&row.body).map(str::to_string),
        files: row.files.clone(),
        commits: turn_commits(&row.body),
        commits_after: Vec::new(),
        request_id: request_id_from_body(&row.body).map(str::to_string),
    }
}

/// Which commits `git_commits` lists.
enum CommitFilter<'a> {
    /// Commits that touched one of these paths.
    Paths(&'a [String]),
    /// Commits whose message has every one of these words, in any letter case.
    Words(&'a BTreeSet<String>),
}

/// Commits matching `filter`, newest first. Empty outside a git repository.
async fn git_commits(
    root: &Path,
    filter: CommitFilter<'_>,
    since_ms: Option<i64>,
    limit: usize,
) -> Vec<HistoryEntry> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.current_dir(root).args([
        "log",
        "-n",
        &limit.to_string(),
        "--format=%x00%h%x09%ct%x09%s",
        "--name-only",
    ]);
    if let Some(since) = since_ms {
        cmd.arg(format!("--since=@{}", since.div_euclid(1000)));
    }
    match filter {
        CommitFilter::Paths(pathspecs) => {
            cmd.arg("--").args(pathspecs);
        }
        CommitFilter::Words(words) => {
            if words.is_empty() {
                return Vec::new();
            }
            cmd.args(["--fixed-strings", "--regexp-ignore-case", "--all-match"]);
            cmd.args(words.iter().map(|word| format!("--grep={word}")));
        }
    }
    let Ok(output) = cmd.output().await else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .filter_map(|chunk| {
            let mut lines = chunk.lines();
            let mut head = lines.next()?.splitn(3, '\t');
            let (hash, secs, subject) = (head.next()?, head.next()?, head.next()?);
            Some(HistoryEntry {
                at_ms: secs.parse::<i64>().ok()? * 1000,
                kind: "commit".to_string(),
                id: hash.to_string(),
                title: subject.to_string(),
                outcome: None,
                request_id: None,
                files: lines
                    .filter(|l| !l.trim().is_empty())
                    .map(str::to_string)
                    .collect(),
                commits: Vec::new(),
                commits_after: Vec::new(),
            })
        })
        // git ignores a --since from the year 2100 on, so it is not the only filter.
        .filter(|entry| since_ms.is_none_or(|since| entry.at_ms >= since))
        .collect()
}

/// Turns and commits that touched the query, newest first.
pub async fn history(
    pool: &SqlitePool,
    root: &Path,
    query: &HistoryQuery,
) -> Result<Vec<HistoryEntry>, AxError> {
    let text = query.query.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(row) = crate::store::turn_by_request_id(pool, text).await? {
        return Ok(vec![turn_entry(&row)]);
    }
    let limit = if query.limit == 0 { 20 } else { query.limit };
    // An end date is applied after the newest-first lookups, so those read further back.
    let fetch = if query.until_ms.is_some() {
        limit.max(UNTIL_FETCH)
    } else {
        limit
    };
    let mut verbatim: Vec<String> = Vec::new();
    let paths = resolve_paths(pool, text).await?;
    let mut entries: Vec<HistoryEntry> = if !paths.is_empty() || looks_like_path(text) {
        let pathspecs = if paths.is_empty() {
            vec![text.to_string()]
        } else {
            paths.clone()
        };
        let mut files = paths.clone();
        files.push(text.to_string());
        let turns =
            crate::store::matching_turn_rows(pool, query.since_ms, &[], &files, Some(text), fetch)
                .await?;
        let mut found: Vec<HistoryEntry> = turns.iter().map(turn_entry).collect();
        found.extend(
            git_commits(root, CommitFilter::Paths(&pathspecs), query.since_ms, fetch).await,
        );
        found
    } else {
        let words = significant_words(text);
        // A turn that holds the query word for word always belongs to the
        // answer and comes first; ranked recall adds the related ones.
        verbatim = crate::store::turn_ids_holding(pool, text, fetch).await?;
        let mut recalled = verbatim.clone();
        for id in recalled_turn_ids(pool, text, fetch.max(RECALL_CANDIDATES)).await? {
            if !recalled.contains(&id) {
                recalled.push(id);
            }
        }
        let turns = crate::store::matching_turn_rows(
            pool,
            query.since_ms,
            &recalled,
            &[],
            None,
            recalled.len(),
        )
        .await?;
        let mut found: Vec<HistoryEntry> = turns
            .iter()
            .filter(|row| verbatim.contains(&row.id) || shared_words(&words, row) >= 1)
            .map(turn_entry)
            .collect();
        found.extend(git_commits(root, CommitFilter::Words(&words), query.since_ms, fetch).await);
        found
    };
    if query.archive {
        if let Ok(archived) = crate::brain::archive_history(pool, text, query.since_ms).await {
            let seen: std::collections::BTreeSet<String> =
                entries.iter().map(|entry| entry.id.clone()).collect();
            for entry in archived {
                if !seen.contains(&entry.id) {
                    entries.push(entry);
                }
            }
        }
    }
    if let Some(until) = query.until_ms {
        entries.retain(|entry| entry.at_ms <= until);
    }
    entries.sort_by_key(|e| (!verbatim.contains(&e.id), std::cmp::Reverse(e.at_ms)));
    entries.truncate(limit);
    attach_following_commits(pool, root, &mut entries).await;
    Ok(entries)
}

/// How many later turns are read to decide which turn a commit follows.
const LATER_TURNS: usize = 64;
/// A commit made longer after a turn than this is not attributed to it.
const FOLLOW_WINDOW_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// At most this many turns of one listing get their following commits looked up.
const FOLLOW_LOOKUPS: usize = 10;

/// For a turn that recorded no commit of its own: the commits made after it that touch its files,
/// up to the next turn that touched the same files. An agent often commits after the turn ends.
async fn attach_following_commits(pool: &SqlitePool, root: &Path, entries: &mut [HistoryEntry]) {
    let mut lookups = 0usize;
    for entry in entries.iter_mut() {
        if entry.kind != TURN_KIND || !entry.commits.is_empty() || entry.files.is_empty() {
            continue;
        }
        if lookups == FOLLOW_LOOKUPS {
            break;
        }
        lookups += 1;
        let Ok(later) = crate::store::turns_after(pool, entry.at_ms, LATER_TURNS).await else {
            continue;
        };
        let mut until_ms = entry.at_ms.saturating_add(FOLLOW_WINDOW_MS);
        if later.len() == LATER_TURNS {
            if let Some(last) = later.last() {
                until_ms = until_ms.min(last.created_at);
            }
        }
        let from_secs = entry.at_ms.div_euclid(1000);
        let mut cmd = tokio::process::Command::new("git");
        cmd.current_dir(root).args([
            "log",
            "-n",
            "50",
            "--format=%x00%H%x09%ct",
            "--name-only",
            &format!("--since=@{}", from_secs - 1),
            &format!("--until=@{}", until_ms.div_euclid(1000) + 1),
            "--",
        ]);
        cmd.args(entry.files.iter().map(|file| format!(":(literal){file}")));
        let Ok(output) = cmd.output().await else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let recorded: BTreeSet<String> = later
            .iter()
            .flat_map(|row| turn_commits(&row.body))
            .collect();
        let mut following: Vec<(i64, String)> = Vec::new();
        for chunk in String::from_utf8_lossy(&output.stdout).split('\0') {
            let mut lines = chunk.lines();
            let Some((hash, secs)) = lines.next().and_then(|head| head.split_once('\t')) else {
                continue;
            };
            let Ok(secs) = secs.trim().parse::<i64>() else {
                continue;
            };
            if secs < from_secs || secs > until_ms.div_euclid(1000) || recorded.contains(hash) {
                continue;
            }
            let files: BTreeSet<&str> = lines.map(str::trim).filter(|l| !l.is_empty()).collect();
            let taken_by_later_turn = later.iter().any(|row| {
                row.created_at.div_euclid(1000) <= secs
                    && row.files.iter().any(|file| files.contains(file.as_str()))
            });
            if !taken_by_later_turn {
                following.push((secs, hash.to_string()));
            }
        }
        following.sort();
        entry.commits_after = following.into_iter().map(|(_, hash)| hash).collect();
    }
}

/// One turn with its full outcome.
pub async fn history_entry(pool: &SqlitePool, id: &str) -> Result<Option<HistoryEntry>, AxError> {
    if let Some(row) = crate::store::get(pool, id)
        .await?
        .filter(|row| row.kind == TURN_KIND)
    {
        return Ok(Some(turn_entry(&row)));
    }
    Ok(crate::store::turn_by_request_id(pool, id)
        .await?
        .map(|row| turn_entry(&row)))
}

fn listing_entry(entry: &HistoryEntry, outcome_chars: usize) -> String {
    let mut text = format!(
        "{} {} {}: {}\n",
        format_when(entry.at_ms),
        entry.kind,
        entry.id,
        one_line(&entry.title)
    );
    if let Some(id) = &entry.request_id {
        text.push_str(&format!("  Request: {id}\n"));
    }
    if let Some(outcome) = &entry.outcome {
        text.push_str(&format!("  Outcome: {}\n", clip(outcome, outcome_chars)));
    }
    if !entry.files.is_empty() {
        let shown: Vec<&str> = entry
            .files
            .iter()
            .take(LISTING_FILES)
            .map(String::as_str)
            .collect();
        text.push_str(&format!("  Files: {}", shown.join(", ")));
        if entry.files.len() > shown.len() {
            text.push_str(&format!(" (+{} more)", entry.files.len() - shown.len()));
        }
        text.push('\n');
    }
    if !entry.commits.is_empty() {
        text.push_str(&format!("  Commits: {}\n", entry.commits.join("; ")));
    }
    if !entry.commits_after.is_empty() {
        text.push_str(&format!(
            "  Commits after the turn: {}\n",
            entry.commits_after.join("; ")
        ));
    }
    text
}

/// Plain-text history listing; outcomes are cut to `outcome_chars`.
pub fn format_history(entries: &[HistoryEntry], outcome_chars: usize) -> String {
    if entries.is_empty() {
        return "No matching turns or commits.".to_string();
    }
    entries
        .iter()
        .map(|e| listing_entry(e, outcome_chars))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The start of a `--since` value: a `YYYY-MM-DD` date or a named period
/// such as "last week" or "gisteren".
pub fn period_since(text: &str, now_ms: i64) -> Option<i64> {
    named_period(text, now_ms).map(|(start, _)| start)
}

/// The end of an `--until` value: the last moment of the date or named period.
pub fn period_until(text: &str, now_ms: i64) -> Option<i64> {
    named_period(text, now_ms).map(|(_, end)| end)
}

/// Local midnight of a `YYYY-MM-DD` date, in epoch milliseconds.
pub fn parse_since(date: &str) -> Option<i64> {
    use chrono::TimeZone;
    let day = chrono::NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?;
    let midnight = day.and_hms_opt(0, 0, 0)?;
    chrono::Local
        .from_local_datetime(&midnight)
        .earliest()
        .map(|t| t.timestamp_millis())
}

/// The last millisecond of a `YYYY-MM-DD` date in local time.
pub fn parse_until(date: &str) -> Option<i64> {
    parse_since(date).map(|start| start + 24 * 60 * 60 * 1000 - 1)
}

/// `YYYY-MM-DD HH:MM` in local time.
pub fn format_when(ms: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(ms).single() {
        Some(local) => local.format("%Y-%m-%d %H:%M").to_string(),
        None => chrono::DateTime::from_timestamp_millis(ms)
            .map(|utc| utc.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default(),
    }
}

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Local midnight of `day`.
fn day_start(day: chrono::NaiveDate) -> Option<i64> {
    use chrono::TimeZone;
    chrono::Local
        .from_local_datetime(&day.and_hms_opt(0, 0, 0)?)
        .earliest()
        .map(|t| t.timestamp_millis())
}

/// Relative periods a person names, in English and Dutch, longest first so
/// "last week" wins over "week".
const PERIODS: &[(&str, &str)] = &[
    // A part of a day: "gisterochtend" was a topic word, so "what did I ask you
    // yesterday morning" searched all time (2026-12-13 end-to-end run).
    ("yesterday morning", "-1d@m"),
    ("yesterday afternoon", "-1d@a"),
    ("yesterday evening", "-1d@e"),
    ("gisterochtend", "-1d@m"),
    ("gistermorgen", "-1d@m"),
    ("gistermiddag", "-1d@a"),
    ("gisteravond", "-1d@e"),
    ("gisterenochtend", "-1d@m"),
    ("gisterenmorgen", "-1d@m"),
    ("gisterenmiddag", "-1d@a"),
    ("gisterenavond", "-1d@e"),
    ("gisternacht", "-1d@e"),
    ("last night", "-1d@e"),
    ("this morning", "0d@m"),
    ("this afternoon", "0d@a"),
    ("this evening", "0d@e"),
    ("vanochtend", "0d@m"),
    ("vanmorgen", "0d@m"),
    ("vanmiddag", "0d@a"),
    ("vanavond", "0d@e"),
    ("the day before yesterday", "-2d"),
    ("eergisteren", "-2d"),
    ("yesterday", "-1d"),
    ("gisteren", "-1d"),
    ("today", "0d"),
    ("vandaag", "0d"),
    ("this week", "0w"),
    ("deze week", "0w"),
    ("last week", "-1w"),
    ("past week", "7"),
    ("previous week", "-1w"),
    ("vorige week", "-1w"),
    ("afgelopen week", "7"),
    ("this month", "0m"),
    ("deze maand", "0m"),
    ("last month", "-1m"),
    ("vorige maand", "-1m"),
    ("afgelopen maand", "30"),
];

/// The local period a word or phrase names, in English or Dutch. `now_ms` is
/// the moment it is relative to; weeks start on Monday.
///
/// - a date: `2026-12-10`, "27 november", "November 27th", "3 december 2025";
/// - a day: today, yesterday, a part of either, "last Monday" / "afgelopen maandag";
/// - a week, month or year: this / last week, month or year, "in oktober",
///   "October 2025", "begin november", "eind november", "in 2025",
///   "last weekend";
/// - a count back: "3 days ago" is that day, "two weeks ago" that calendar
///   week, "een maand geleden" that calendar month, "a year ago" that year
///   (so one of each is yesterday, last week, last month and last year);
/// - a stretch until now: "last 3 days", "afgelopen twee weken", "since
///   Monday", "sinds 1 december";
/// - a week by its number or place: "week 49", "week 2 2025", "the week
///   before last";
/// - a quarter: this / last quarter, "Q3", "Q3 2025", "derde kwartaal";
/// - a day of the month said alone: "the 12th", "op de 3e" is the newest one.
pub fn named_period(text: &str, now_ms: i64) -> Option<(i64, i64)> {
    let lower = text.trim().to_lowercase();
    if let Some(start) = parse_since(&lower) {
        return Some((start, start + DAY_MS - 1));
    }
    let tokens = period_tokens(&lower);
    let words: Vec<&str> = tokens.iter().map(|t| t.2).collect();
    phrase_period(&words, now_ms, false).or_else(|| day_alone(&words, now_ms))
}

/// The words of a phrase with their byte ranges: letters and digits, and a
/// `-` inside a word (`2026-12-10`).
fn period_tokens(lower: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut push = |from: usize, to: usize| {
        let word = lower[from..to].trim_matches('-');
        if !word.is_empty() {
            let at = from + lower[from..to].find(word).unwrap_or(0);
            out.push((at, at + word.len(), word));
        }
    };
    for (i, c) in lower.char_indices() {
        if c.is_alphanumeric() || c == '-' {
            start.get_or_insert(i);
        } else if let Some(from) = start.take() {
            push(from, i);
        }
    }
    if let Some(from) = start {
        push(from, lower.len());
    }
    out
}

/// A count a person writes: digits, or a word up to twelve.
fn count_word(word: &str) -> Option<i64> {
    const WORDS: &[(&str, i64)] = &[
        ("a", 1),
        ("an", 1),
        ("one", 1),
        ("een", 1),
        ("één", 1),
        ("two", 2),
        ("twee", 2),
        ("three", 3),
        ("drie", 3),
        ("four", 4),
        ("vier", 4),
        ("five", 5),
        ("vijf", 5),
        ("six", 6),
        ("zes", 6),
        ("seven", 7),
        ("zeven", 7),
        ("eight", 8),
        ("acht", 8),
        ("nine", 9),
        ("negen", 9),
        ("ten", 10),
        ("tien", 10),
        ("eleven", 11),
        ("elf", 11),
        ("twelve", 12),
        ("twaalf", 12),
    ];
    if let Ok(n) = word.parse::<i64>() {
        return (1..=366).contains(&n).then_some(n);
    }
    WORDS.iter().find(|(w, _)| *w == word).map(|(_, n)| *n)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Unit {
    Day,
    Week,
    Month,
    Year,
}

fn unit_word(word: &str) -> Option<Unit> {
    match word {
        "day" | "days" | "dag" | "dagen" => Some(Unit::Day),
        "week" | "weeks" | "weken" => Some(Unit::Week),
        "month" | "months" | "maand" | "maanden" => Some(Unit::Month),
        "year" | "years" | "jaar" | "jaren" => Some(Unit::Year),
        _ => None,
    }
}

/// 1–12 for a month's name; an abbreviation counts only next to a day number.
fn month_word(word: &str, short: bool) -> Option<u32> {
    const FULL: &[(&str, u32)] = &[
        ("january", 1),
        ("januari", 1),
        ("february", 2),
        ("februari", 2),
        ("march", 3),
        ("maart", 3),
        ("april", 4),
        ("may", 5),
        ("mei", 5),
        ("june", 6),
        ("juni", 6),
        ("july", 7),
        ("juli", 7),
        ("august", 8),
        ("augustus", 8),
        ("september", 9),
        ("october", 10),
        ("oktober", 10),
        ("november", 11),
        ("december", 12),
    ];
    const SHORT: &[(&str, u32)] = &[
        ("jan", 1),
        ("feb", 2),
        ("mar", 3),
        ("mrt", 3),
        ("apr", 4),
        ("jun", 6),
        ("jul", 7),
        ("aug", 8),
        ("sep", 9),
        ("sept", 9),
        ("oct", 10),
        ("okt", 10),
        ("nov", 11),
        ("dec", 12),
    ];
    let short: &[(&str, u32)] = if short { SHORT } else { &[] };
    FULL.iter()
        .chain(short)
        .find(|(w, _)| *w == word)
        .map(|(_, m)| *m)
}

fn weekday_word(word: &str) -> Option<chrono::Weekday> {
    use chrono::Weekday::*;
    match word {
        "monday" | "maandag" => Some(Mon),
        "tuesday" | "dinsdag" => Some(Tue),
        "wednesday" | "woensdag" => Some(Wed),
        "thursday" | "donderdag" => Some(Thu),
        "friday" | "vrijdag" => Some(Fri),
        "saturday" | "zaterdag" => Some(Sat),
        "sunday" | "zondag" => Some(Sun),
        _ => None,
    }
}

/// A day of the month: `27`, `27th`, `27e`, `3de`, `1st`.
fn day_number(word: &str) -> Option<u32> {
    let digits: String = word.chars().take_while(char::is_ascii_digit).collect();
    let rest = &word[digits.len()..];
    if digits.is_empty() || !matches!(rest, "" | "st" | "nd" | "rd" | "th" | "e" | "de" | "ste") {
        return None;
    }
    digits.parse().ok().filter(|d| (1..=31).contains(d))
}

fn year_number(word: &str, today: chrono::NaiveDate) -> Option<i32> {
    use chrono::Datelike;
    if word.len() != 4 {
        return None;
    }
    word.parse::<i32>()
        .ok()
        .filter(|y| (2000..=today.year()).contains(y))
}

/// 1–4 for a quarter written as a number or a place: `q3`, `3`, `third`, `3e`, `derde`.
fn quarter_number(word: &str) -> Option<u32> {
    match word {
        "q1" | "1" | "1st" | "1e" | "first" | "eerste" => Some(1),
        "q2" | "2" | "2nd" | "2e" | "second" | "tweede" => Some(2),
        "q3" | "3" | "3rd" | "3e" | "third" | "derde" => Some(3),
        "q4" | "4" | "4th" | "4e" | "fourth" | "vierde" => Some(4),
        _ => None,
    }
}

fn is_quarter(word: &str) -> bool {
    matches!(word, "quarter" | "kwartaal")
}

/// A day of the month said alone, "on the 12th", "op de 3e": the newest such
/// day. Its own reader, because in a sentence "the 3rd" is as often a line, a
/// step or an item: a question gets it only when it is about nothing else.
fn day_alone(words: &[&str], now_ms: i64) -> Option<(i64, i64)> {
    use chrono::{Datelike, TimeZone};
    let word = match words {
        ["on" | "op", "the" | "de", d] | ["on" | "op", d] | ["the" | "de", d] | [d] => *d,
        _ => return None,
    };
    // "12" alone is a number; "12th" and "12e" are a day.
    if !word.chars().any(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let number = day_number(word)?;
    let today = chrono::Local
        .timestamp_millis_opt(now_ms)
        .single()?
        .date_naive();
    let month = if number <= today.day() {
        today.with_day(1)?
    } else {
        today
            .with_day(1)?
            .checked_sub_months(chrono::Months::new(1))?
    };
    let date = month.with_day(number)?;
    let start = day_start(date)?;
    Some((
        start,
        (day_start(date.succ_opt()?)? - 1).min(now_ms.max(start)),
    ))
}

const LAST_WORDS: &[&str] = &["last", "past", "previous", "afgelopen", "vorige", "vorig"];
/// How far back a month, a week or a date without a year is read in a sentence.
const HALF_YEAR_DAYS: i64 = 186;

/// The period `words` name as a whole. `in_question` is the reading of bare
/// words inside a sentence: a month, year or weekday alone is then no period
/// ("may", "2025", "maandag" say too little without "in", "last" or a day next
/// to them).
fn phrase_period(words: &[&str], now_ms: i64, in_question: bool) -> Option<(i64, i64)> {
    period_of(words, now_ms, in_question, in_question)
}

/// [`phrase_period`]; `sentence` stays true behind "in", "on" and "since" of
/// a sentence, where a date still to come is no period: "merge it on 24
/// december" is a plan, not history.
fn period_of(words: &[&str], now_ms: i64, in_question: bool, sentence: bool) -> Option<(i64, i64)> {
    use chrono::{Datelike, TimeZone};
    if words.is_empty() || words.len() > 5 {
        return None;
    }
    let today = chrono::Local
        .timestamp_millis_opt(now_ms)
        .single()?
        .date_naive();
    let day = |d: chrono::NaiveDate| -> Option<(i64, i64)> {
        let start = day_start(d)?;
        Some((
            start,
            (day_start(d.succ_opt()?)? - 1).min(now_ms.max(start)),
        ))
    };
    let span = |from: chrono::NaiveDate, to_excl: chrono::NaiveDate| -> Option<(i64, i64)> {
        let start = day_start(from)?;
        Some((start, (day_start(to_excl)? - 1).min(now_ms.max(start))))
    };
    let month_span = |year: i32, month: u32| -> Option<(chrono::NaiveDate, chrono::NaiveDate)> {
        let first = chrono::NaiveDate::from_ymd_opt(year, month, 1)?;
        Some((first, first.checked_add_months(chrono::Months::new(1))?))
    };
    // The newest such month that has begun.
    let month_year = |month: u32| -> i32 {
        if month <= today.month() {
            today.year()
        } else {
            today.year() - 1
        }
    };
    let week_start = today - chrono::Duration::days(today.weekday().num_days_from_monday() as i64);
    // In a sentence a month, a week or a date that names no year is one of the
    // last half year: "in januari", said in December, is as likely the one to
    // come. As a value for `since` it is the newest one.
    let recent = |from: chrono::NaiveDate| !sentence || (today - from).num_days() <= HALF_YEAR_DAYS;

    // "in oktober", "op 27 november", "on December 10th", "during 2025".
    if words.len() >= 2 && matches!(words[0], "in" | "op" | "on" | "during" | "tijdens" | "at") {
        return period_of(&words[1..], now_ms, false, sentence);
    }
    // "since Monday", "sinds vorige week", "sinds 1 december": from there until now.
    if words.len() >= 2 && matches!(words[0], "since" | "sinds" | "vanaf") {
        // "Since" is about what is past: the newest such day or month.
        let (start, _) = period_of(&words[1..], now_ms, false, false)?;
        return (start <= now_ms).then_some((start, now_ms));
    }
    let joined = words.join(" ");
    if words.len() == 1 {
        if let Some(start) = parse_since(words[0]) {
            return Some((start, start + DAY_MS - 1));
        }
    }
    // "last 3 days", "afgelopen twee weken", "de laatste 2 maanden": until now.
    let stretch = match words {
        [first, n, unit] if matches!(*first, "last" | "past" | "afgelopen" | "laatste") => {
            count_word(n).zip(unit_word(unit))
        }
        ["de", first, n, unit] | ["the", first, n, unit]
            if matches!(*first, "last" | "past" | "afgelopen" | "laatste") =>
        {
            count_word(n).zip(unit_word(unit))
        }
        _ => None,
    };
    if let Some((n, unit)) = stretch {
        let from = match unit {
            Unit::Day => today - chrono::Duration::days(n - 1),
            Unit::Week => today - chrono::Duration::days(7 * n - 1),
            Unit::Month => today.checked_sub_months(chrono::Months::new(n as u32))?,
            Unit::Year => today.checked_sub_months(chrono::Months::new(12 * n as u32))?,
        };
        return Some((day_start(from)?, now_ms));
    }
    // "3 days ago", "twee weken geleden", "een maand geleden", "a year ago":
    // that day, calendar week, month or year.
    if let [n, unit, back] = words {
        if matches!(*back, "ago" | "geleden" | "terug" | "back") {
            if let Some((n, unit)) = count_word(n).zip(unit_word(unit)) {
                return match unit {
                    Unit::Day => day(today - chrono::Duration::days(n)),
                    Unit::Week => {
                        let from = week_start - chrono::Duration::days(7 * n);
                        span(from, from + chrono::Duration::days(7))
                    }
                    Unit::Month => {
                        let first = today
                            .with_day(1)?
                            .checked_sub_months(chrono::Months::new(n as u32))?;
                        let (from, to) = month_span(first.year(), first.month())?;
                        span(from, to)
                    }
                    Unit::Year => {
                        let year = today.year() - n as i32;
                        span(
                            chrono::NaiveDate::from_ymd_opt(year, 1, 1)?,
                            chrono::NaiveDate::from_ymd_opt(year + 1, 1, 1)?,
                        )
                    }
                };
            }
        }
    }
    if let Some(code) = PERIODS
        .iter()
        .find(|(phrase, _)| joined == *phrase)
        .map(|p| p.1)
    {
        return coded_period(code, today, now_ms);
    }
    match words {
        ["the", "week", "before", "last"] | ["week", "before", "last"] | ["eervorige", "week"] => {
            let from = week_start - chrono::Duration::days(14);
            return span(from, from + chrono::Duration::days(7));
        }
        // "week 49": that ISO week of this year, or of last year when this
        // year's is still to come; "week 49 2025" names its year.
        ["week", n] | ["week", n, _] => {
            let week = n.parse::<u32>().ok().filter(|w| (1..=53).contains(w));
            let year = match words.get(2) {
                Some(y) => year_number(y, today),
                None => Some(today.year()),
            };
            if let Some((week, year)) = week.zip(year) {
                let monday = |y: i32| {
                    chrono::NaiveDate::from_isoywd_opt(y, week, chrono::Weekday::Mon)
                        .filter(|day| *day <= today)
                };
                let from = monday(year).or_else(|| {
                    if words.len() == 2 {
                        monday(year - 1)
                    } else {
                        None
                    }
                })?;
                if words.len() == 2 && !recent(from) {
                    return None;
                }
                return span(from, from + chrono::Duration::days(7));
            }
        }
        ["this", "year"] | ["dit", "jaar"] => {
            return Some((
                day_start(chrono::NaiveDate::from_ymd_opt(today.year(), 1, 1)?)?,
                now_ms,
            ));
        }
        ["last", "year"] | ["previous", "year"] | ["vorig", "jaar"] | ["afgelopen", "jaar"] => {
            return span(
                chrono::NaiveDate::from_ymd_opt(today.year() - 1, 1, 1)?,
                chrono::NaiveDate::from_ymd_opt(today.year(), 1, 1)?,
            );
        }
        // "this quarter", "dit kwartaal": from its first day until now.
        ["this" | "dit", unit] if is_quarter(unit) => {
            let first =
                chrono::NaiveDate::from_ymd_opt(today.year(), (today.month() - 1) / 3 * 3 + 1, 1)?;
            return Some((day_start(first)?, now_ms));
        }
        // "last quarter", "vorig kwartaal": the calendar quarter before this one.
        [which, unit] if is_quarter(unit) && LAST_WORDS.contains(which) => {
            let first =
                chrono::NaiveDate::from_ymd_opt(today.year(), (today.month() - 1) / 3 * 3 + 1, 1)?;
            return span(first.checked_sub_months(chrono::Months::new(3))?, first);
        }
        // The newest Saturday and Sunday that have begun; "this weekend" on a
        // weekday is the one before too: nothing was done in one to come.
        [which, "weekend"]
            if LAST_WORDS.contains(which) || matches!(*which, "this" | "dit" | "het" | "the") =>
        {
            let back = (today.weekday().num_days_from_monday() as i64 + 2) % 7;
            let mut saturday = today - chrono::Duration::days(back);
            if LAST_WORDS.contains(which) && back <= 1 {
                saturday -= chrono::Duration::days(7);
            }
            return span(saturday, saturday + chrono::Duration::days(2));
        }
        // "last Monday", "afgelopen maandag": the newest one before today.
        [which, weekday] if LAST_WORDS.contains(which) => {
            if let Some(weekday) = weekday_word(weekday) {
                let mut back = (today.weekday().num_days_from_monday() as i64
                    - weekday.num_days_from_monday() as i64)
                    .rem_euclid(7);
                if back == 0 {
                    back = 7;
                }
                return day(today - chrono::Duration::days(back));
            }
        }
        // After "since" or "on": the newest such day, today too.
        [weekday] if !in_question => {
            if let Some(weekday) = weekday_word(weekday) {
                let back = (today.weekday().num_days_from_monday() as i64
                    - weekday.num_days_from_monday() as i64)
                    .rem_euclid(7);
                return day(today - chrono::Duration::days(back));
            }
        }
        _ => {}
    }
    // A month: "oktober", "october 2025", "begin november", "last October".
    let month_of =
        |name: &str, year: Option<i32>| -> Option<(chrono::NaiveDate, chrono::NaiveDate)> {
            let month = month_word(name, false)?;
            month_span(year.unwrap_or_else(|| month_year(month)), month)
        };
    match words {
        [name] if !in_question => {
            if let Some((from, to)) = month_of(name, None).filter(|(from, _)| recent(*from)) {
                return span(from, to);
            }
            if let Some(year) = year_number(name, today) {
                return span(
                    chrono::NaiveDate::from_ymd_opt(year, 1, 1)?,
                    chrono::NaiveDate::from_ymd_opt(year + 1, 1, 1)?,
                );
            }
        }
        [name, year] => {
            if let Some((from, to)) = year_number(year, today).and_then(|y| month_of(name, Some(y)))
            {
                return span(from, to);
            }
        }
        _ => {}
    }
    if let [part, name] = words {
        if let Some((from, to)) = month_of(name, None) {
            match *part {
                "begin" | "early" | "start" if recent(from) => {
                    return span(from, from + chrono::Duration::days(10))
                }
                "half" | "mid" | "midden" if recent(from) => {
                    return span(
                        from + chrono::Duration::days(10),
                        from + chrono::Duration::days(20),
                    )
                }
                "eind" | "late" | "end" if recent(from) => {
                    return span(from + chrono::Duration::days(20), to)
                }
                which if LAST_WORDS.contains(&which) => {
                    // "last October" in October is the one a year back.
                    let month = month_word(name, false)?;
                    let year = if month < today.month() {
                        today.year()
                    } else {
                        today.year() - 1
                    };
                    let (from, to) = month_span(year, month)?;
                    return span(from, to);
                }
                _ => {}
            }
        }
    }
    // A date: "27 november", "november 27th", with a year or the newest one.
    let dated = match words {
        [d, m] => day_number(d)
            .zip(month_word(m, true))
            .or_else(|| day_number(m).zip(month_word(d, true)))
            .map(|(d, m)| (d, m, None)),
        [a, b, y] => year_number(y, today).and_then(|y| {
            day_number(a)
                .zip(month_word(b, true))
                .or_else(|| day_number(b).zip(month_word(a, true)))
                .map(|(d, m)| (d, m, Some(y)))
        }),
        _ => None,
    };
    if let Some((d, m, year)) = dated {
        let date = match year {
            Some(y) => chrono::NaiveDate::from_ymd_opt(y, m, d)?,
            None => {
                let this = chrono::NaiveDate::from_ymd_opt(today.year(), m, d);
                match this {
                    Some(date) if date <= today => date,
                    // A day still to come: in a sentence a plan, as a value
                    // for `since` the one of last year.
                    Some(_) if sentence => return None,
                    _ => chrono::NaiveDate::from_ymd_opt(today.year() - 1, m, d)?,
                }
            }
        };
        if year.is_none() && !recent(date) {
            return None;
        }
        return day(date);
    }
    // A quarter by its number: "q3", "q3 2025", "derde kwartaal", "kwartaal 3",
    // "third quarter 2025". Without a year the newest one that has begun.
    let numbered = match words {
        [q] if !in_question && q.starts_with('q') => quarter_number(q).map(|q| (q, None)),
        [q, y] if q.starts_with('q') => quarter_number(q).zip(year_number(y, today).map(Some)),
        [q, unit] if is_quarter(unit) => quarter_number(q).map(|q| (q, None)),
        [unit, q] if is_quarter(unit) => quarter_number(q).map(|q| (q, None)),
        [q, unit, y] if is_quarter(unit) => quarter_number(q).zip(year_number(y, today).map(Some)),
        [unit, q, y] if is_quarter(unit) => quarter_number(q).zip(year_number(y, today).map(Some)),
        _ => None,
    };
    if let Some((quarter, year)) = numbered {
        let first_month = (quarter - 1) * 3 + 1;
        let first = chrono::NaiveDate::from_ymd_opt(
            year.unwrap_or_else(|| month_year(first_month)),
            first_month,
            1,
        )?;
        if first > today || (year.is_none() && !recent(first)) {
            return None;
        }
        return span(first, first.checked_add_months(chrono::Months::new(3))?);
    }
    // "het afgelopen kwartaal", "the last weekend": the article says nothing.
    if words.len() >= 2 && matches!(words[0], "de" | "het" | "the") {
        return period_of(&words[1..], now_ms, in_question, sentence);
    }
    None
}

/// The period of a [`PERIODS`] code.
fn coded_period(code: &str, today: chrono::NaiveDate, now_ms: i64) -> Option<(i64, i64)> {
    use chrono::Datelike;
    let days = |n: i64| -> Option<(i64, i64)> {
        let start = day_start(today - chrono::Duration::days(n - 1))?;
        Some((start, now_ms))
    };
    if let Some((day, part)) = code.split_once('@') {
        let back = if day == "-1d" { 1 } else { 0 };
        let start = day_start(today - chrono::Duration::days(back))?;
        // Morning until noon, afternoon until six, evening until midnight.
        let (from, to) = match part {
            "m" => (0, 12),
            "a" => (12, 18),
            _ => (18, 24),
        };
        let hour = 60 * 60 * 1000;
        let end = (start + to * hour - 1).min(if back == 0 { now_ms } else { i64::MAX });
        return Some((start + from * hour, end));
    }
    let week_start = today - chrono::Duration::days(today.weekday().num_days_from_monday() as i64);
    let month_start = today.with_day(1)?;
    match code {
        "0d" => Some((day_start(today)?, now_ms)),
        "-1d" | "-2d" => {
            let back = if code == "-1d" { 1 } else { 2 };
            let start = day_start(today - chrono::Duration::days(back))?;
            Some((
                start,
                day_start(today - chrono::Duration::days(back - 1))? - 1,
            ))
        }
        "0w" => Some((day_start(week_start)?, now_ms)),
        "-1w" => Some((
            day_start(week_start - chrono::Duration::days(7))?,
            day_start(week_start)? - 1,
        )),
        "0m" => Some((day_start(month_start)?, now_ms)),
        "-1m" => {
            let previous = (month_start - chrono::Duration::days(1)).with_day(1)?;
            Some((day_start(previous)?, day_start(month_start)? - 1))
        }
        n => days(n.parse().ok()?),
    }
}

/// Words that only frame a question about past work ("what did I do last
/// week", "waar was ik in oktober mee bezig"): without other words the
/// question is about the whole period.
const FRAME_WORDS: &[&str] = &[
    "gedaan",
    "gewerkt",
    "gemaakt",
    "gebouwd",
    "doen",
    "deed",
    "deden",
    "werkte",
    "werkten",
    "bouwde",
    "bouwden",
    "bezig",
    "geweest",
    "worked",
    "working",
    "work",
    "doing",
    "built",
    "build",
    "building",
    "busy",
    "happened",
    "gebeurd",
    "gebeurde",
    "activiteit",
    "activiteiten",
    "activity",
    "activities",
    "overzicht",
    "overview",
    "allemaal",
    "everything",
    "summary",
    "samenvatting",
    "geef",
    "give",
    "toon",
    "show",
    "laat",
    "zien",
    "vertel",
    "tell",
    "lijst",
    "list",
    // "Kijk wat ik gisterenavond deed", "what did we ship earlier this month".
    "check",
    "controleer",
    "kijk",
    "bekijk",
    "look",
    "earlier",
    "eerder",
    "ship",
    "shipped",
    "opgeleverd",
    "delivered",
    "afgerond",
    "finished",
    // "Noem de voornaamste onderwerpen, met een datum": how the answer is wanted.
    "noem",
    "benoem",
    "belangrijkste",
    "voornaamste",
    "onderwerp",
    "onderwerpen",
    "datum",
    "datums",
    "topics",
    "dates",
    "highlights",
    "hoofdpunten",
    // Words that only fill a question: "kijk eens wat ik gisteren deed".
    "eens",
    "even",
    "zoal",
    "precies",
    "eigenlijk",
    "ongeveer",
    "alweer",
    "exactly",
    "roughly",
    "actually",
];

/// A period named inside a question, and the question's words without it:
/// the first run of up to five words that [`named_period`] reads, longest
/// first. `None` when the text names no period.
pub fn period_in_question(text: &str, now_ms: i64) -> Option<((i64, i64), String)> {
    let lower = text.to_lowercase();
    let tokens = period_tokens(&lower);
    let words: Vec<&str> = tokens.iter().map(|t| t.2).collect();
    for i in 0..words.len() {
        for len in (1..=5.min(words.len() - i)).rev() {
            let Some(period) = phrase_period(&words[i..i + len], now_ms, true) else {
                continue;
            };
            let (from, to) = (tokens[i].0, tokens[i + len - 1].1);
            let rest = format!("{}{}", &lower[..from], &lower[to..]);
            return Some((period, rest));
        }
    }
    // "what did I do on the 12th?": a day of the month alone, when the
    // question is about nothing else.
    for i in 0..words.len() {
        for len in (2..=3.min(words.len() - i)).rev() {
            let Some(period) = day_alone(&words[i..i + len], now_ms) else {
                continue;
            };
            let (from, to) = (tokens[i].0, tokens[i + len - 1].1);
            let rest = format!("{}{}", &lower[..from], &lower[to..]);
            if is_period_only(&rest) {
                return Some((period, rest));
            }
        }
    }
    None
}

/// Whether a question has no topic beyond its period: only frame words.
pub fn is_period_only(rest: &str) -> bool {
    significant_words(rest)
        .iter()
        .all(|w| FRAME_WORDS.contains(&w.as_str()))
}

/// Words a question about a period may hold beyond its frame words and still
/// ask what happened in it.
const OPEN_QUESTION_WORDS: usize = 2;

/// Whether `text` asks what happened in the period it names, in words that
/// are no frame words: "wat heb ik vorige week uitgespookt?", "welke dingen
/// heb ik in november opgepakt?". It opens with what, which or where and
/// says little else (`rest` is the text without its period). The list of
/// frame words cannot hold every verb a person uses for work, and such a
/// question got nothing. A task that names a period ("fix the bug of last
/// week") and a question that asks why or when are none.
pub fn is_open_period_question(text: &str, rest: &str) -> bool {
    const OPENERS: &[&str] = &[
        "wat", "welke", "welk", "waar", "waarmee", "waaraan", "what", "which", "where",
    ];
    let lower = text.trim_start().to_lowercase();
    let first = lower
        .split(|c: char| !c.is_alphanumeric())
        .find(|w| !w.is_empty())
        .unwrap_or("");
    OPENERS.contains(&first)
        && significant_words(rest)
            .iter()
            .filter(|w| !FRAME_WORDS.contains(&w.as_str()))
            .count()
            <= OPEN_QUESTION_WORDS
}

#[cfg(test)]
mod period_tests {
    use super::*;
    use chrono::TimeZone;

    fn at(y: i32, m: u32, d: u32, h: u32) -> i64 {
        chrono::Local
            .with_ymd_and_hms(y, m, d, h, 0, 0)
            .earliest()
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn a_period_with_a_verb_of_asking_is_a_history_question() {
        assert!(is_history_question(
            "Wat heb ik je gisterochtend gevraagd over de embedding-modellen?"
        ));
        assert!(is_history_question(
            "Welke pull requests zijn er gisteren op main gemerged?"
        ));
        assert!(!is_history_question("Fix de bug in de recall van gisteren"));
    }

    #[test]
    fn a_part_of_a_day_is_a_period() {
        // Sunday 2026-12-13, 10:30.
        let now = at(2026, 12, 13, 10) + 30 * 60 * 1000;
        assert_eq!(
            named_period("gisterochtend", now),
            Some((at(2026, 12, 12, 0), at(2026, 12, 12, 12) - 1))
        );
        assert_eq!(
            named_period("gisteravond", now),
            Some((at(2026, 12, 12, 18), at(2026, 12, 13, 0) - 1))
        );
        assert_eq!(
            named_period("vanochtend", now),
            Some((at(2026, 12, 13, 0), now))
        );
        let (period, rest) = period_in_question(
            "Wat heb ik je gisterochtend gevraagd over de embedding-modellen?",
            now,
        )
        .unwrap();
        assert_eq!(period, (at(2026, 12, 12, 0), at(2026, 12, 12, 12) - 1));
        assert!(!rest.contains("gisterochtend"), "{rest}");
        let (period, _) = period_in_question("what did I ask yesterday morning", now).unwrap();
        assert_eq!(period.0, at(2026, 12, 12, 0));
    }

    #[test]
    fn named_periods_are_local_days_weeks_and_months() {
        // Friday 2026-12-11, 09:00.
        let now = at(2026, 12, 11, 9);
        assert_eq!(
            named_period("gisteren", now),
            Some((at(2026, 12, 10, 0), at(2026, 12, 11, 0) - 1))
        );
        assert_eq!(
            named_period("vorige week", now),
            Some((at(2026, 11, 30, 0), at(2026, 12, 7, 0) - 1))
        );
        assert_eq!(
            named_period("this week", now),
            Some((at(2026, 12, 7, 0), now))
        );
        assert_eq!(
            named_period("last month", now),
            Some((at(2026, 11, 1, 0), at(2026, 12, 1, 0) - 1))
        );
        assert_eq!(
            named_period("afgelopen 3 dagen", now),
            Some((at(2026, 12, 9, 0), now))
        );
        // "3 days ago" is that one day, in both languages and inside a question.
        let that_day = Some((at(2026, 12, 8, 0), at(2026, 12, 9, 0) - 1));
        assert_eq!(named_period("3 days ago", now), that_day);
        assert_eq!(named_period("3 dagen geleden", now), that_day);
        assert_eq!(
            named_period("1 dag geleden", now),
            named_period("gisteren", now)
        );
        let (period, rest) = period_in_question("wat deed ik 3 dagen geleden", now).unwrap();
        assert_eq!(Some(period), that_day);
        assert!(!rest.contains("geleden"), "{rest}");
        assert_eq!(
            named_period("2026-12-10", now),
            Some((at(2026, 12, 10, 0), at(2026, 12, 11, 0) - 1))
        );
        assert_eq!(named_period("footer", now), None);
    }

    #[test]
    fn a_count_back_is_that_day_week_month_or_year() {
        // Wednesday 2026-12-23, 14:00.
        let now = at(2026, 12, 23, 14);
        let november = Some((at(2026, 11, 1, 0), at(2026, 12, 1, 0) - 1));
        assert_eq!(named_period("een maand geleden", now), november);
        assert_eq!(named_period("a month ago", now), november);
        assert_eq!(
            named_period("1 maand geleden", now),
            named_period("vorige maand", now)
        );
        assert_eq!(
            named_period("2 maanden geleden", now),
            Some((at(2026, 10, 1, 0), at(2026, 11, 1, 0) - 1))
        );
        assert_eq!(
            named_period("a week ago", now),
            named_period("last week", now)
        );
        assert_eq!(
            named_period("twee weken geleden", now),
            Some((at(2026, 12, 7, 0), at(2026, 12, 14, 0) - 1))
        );
        assert_eq!(
            named_period("three weeks ago", now),
            Some((at(2026, 11, 30, 0), at(2026, 12, 7, 0) - 1))
        );
        assert_eq!(
            named_period("drie dagen geleden", now),
            Some((at(2026, 12, 20, 0), at(2026, 12, 21, 0) - 1))
        );
        assert_eq!(
            named_period("a year ago", now),
            Some((at(2025, 1, 1, 0), at(2026, 1, 1, 0) - 1))
        );
        assert_eq!(
            named_period("vorig jaar", now),
            named_period("een jaar geleden", now)
        );
        assert_eq!(
            named_period("dit jaar", now),
            Some((at(2026, 1, 1, 0), now))
        );
        // A stretch runs until now.
        assert_eq!(
            named_period("afgelopen twee weken", now),
            Some((at(2026, 12, 10, 0), now))
        );
        assert_eq!(
            named_period("the last 2 months", now),
            Some((at(2026, 10, 23, 0), now))
        );
    }

    #[test]
    fn a_month_a_date_and_a_weekday_are_periods() {
        // Wednesday 2026-12-23, 14:00.
        let now = at(2026, 12, 23, 14);
        let october = Some((at(2026, 10, 1, 0), at(2026, 11, 1, 0) - 1));
        assert_eq!(named_period("oktober", now), october);
        assert_eq!(named_period("in October", now), october);
        assert_eq!(named_period("october 2026", now), october);
        // A month still to come this year is last year's.
        assert_eq!(
            named_period("in januari", now),
            Some((at(2026, 1, 1, 0), at(2026, 2, 1, 0) - 1))
        );
        // The running month ends now.
        assert_eq!(
            named_period("december", now),
            Some((at(2026, 12, 1, 0), now))
        );
        assert_eq!(
            named_period("oktober 2025", now),
            Some((at(2025, 10, 1, 0), at(2025, 11, 1, 0) - 1))
        );
        assert_eq!(
            named_period("begin november", now),
            Some((at(2026, 11, 1, 0), at(2026, 11, 11, 0) - 1))
        );
        assert_eq!(
            named_period("eind november", now),
            Some((at(2026, 11, 21, 0), at(2026, 12, 1, 0) - 1))
        );
        let the_27th = Some((at(2026, 11, 27, 0), at(2026, 11, 28, 0) - 1));
        assert_eq!(named_period("27 november", now), the_27th);
        assert_eq!(named_period("op 27 november", now), the_27th);
        assert_eq!(named_period("November 27th", now), the_27th);
        assert_eq!(named_period("27 nov 2026", now), the_27th);
        // A date still to come this year is last year's.
        assert_eq!(
            named_period("31 december", now),
            Some((at(2025, 12, 31, 0), at(2026, 1, 1, 0) - 1))
        );
        assert_eq!(named_period("31 februari", now), None);
        let monday = Some((at(2026, 12, 21, 0), at(2026, 12, 22, 0) - 1));
        assert_eq!(named_period("afgelopen maandag", now), monday);
        assert_eq!(named_period("last Monday", now), monday);
        // "last Wednesday" on a Wednesday is a week back.
        assert_eq!(
            named_period("vorige woensdag", now),
            Some((at(2026, 12, 16, 0), at(2026, 12, 17, 0) - 1))
        );
        assert_eq!(
            named_period("sinds maandag", now),
            Some((at(2026, 12, 21, 0), now))
        );
        assert_eq!(
            named_period("since 1 december", now),
            Some((at(2026, 12, 1, 0), now))
        );
        assert_eq!(
            named_period("last weekend", now),
            Some((at(2026, 12, 19, 0), at(2026, 12, 21, 0) - 1))
        );
        assert_eq!(
            named_period("in 2025", now),
            Some((at(2025, 1, 1, 0), at(2026, 1, 1, 0) - 1))
        );
    }

    #[test]
    fn a_question_about_a_month_or_a_count_back_names_its_period() {
        let now = at(2026, 12, 23, 14);
        for (question, start) in [
            ("wat heb ik een maand geleden gedaan?", at(2026, 11, 1, 0)),
            ("waar was ik in oktober mee bezig?", at(2026, 10, 1, 0)),
            ("wat deed ik op 27 november?", at(2026, 11, 27, 0)),
            (
                "wat hebben we twee weken geleden gebouwd?",
                at(2026, 12, 7, 0),
            ),
            (
                "what was I working on three weeks ago?",
                at(2026, 11, 30, 0),
            ),
            (
                "geef een overzicht van wat ik eergisteren heb gedaan",
                at(2026, 12, 21, 0),
            ),
            ("wat heb ik afgelopen maandag gedaan?", at(2026, 12, 21, 0)),
            ("what did we do in November?", at(2026, 11, 1, 0)),
        ] {
            let (period, rest) = period_in_question(question, now)
                .unwrap_or_else(|| panic!("no period in {question:?}"));
            assert_eq!(period.0, start, "{question}");
            assert!(is_period_only(&rest), "{question}: {rest:?}");
            assert!(is_history_question(question), "{question}");
        }
        for (question, start) in [
            (
                "kijk eens wat ik gisterenavond precies heb gedaan",
                at(2026, 12, 22, 18),
            ),
            ("what did we ship earlier this month?", at(2026, 12, 1, 0)),
            ("what did I do the week before last?", at(2026, 12, 7, 0)),
            ("wat hebben we in week 49 gedaan?", at(2026, 11, 30, 0)),
        ] {
            let (period, rest) = period_in_question(question, now)
                .unwrap_or_else(|| panic!("no period in {question:?}"));
            assert_eq!(period.0, start, "{question}");
            assert!(is_period_only(&rest), "{question}: {rest:?}");
        }
        assert_eq!(
            named_period("week 49", now),
            Some((at(2026, 11, 30, 0), at(2026, 12, 7, 0) - 1))
        );
        // The running week ends now; week 1 began in the year before.
        assert_eq!(
            named_period("week 52", now),
            Some((at(2026, 12, 21, 0), now))
        );
        assert_eq!(
            named_period("week 1", now),
            Some((at(2025, 12, 29, 0), at(2026, 1, 5, 0) - 1))
        );
        assert_eq!(
            named_period("week 2 2025", now),
            Some((at(2025, 1, 6, 0), at(2025, 1, 13, 0) - 1))
        );
        // A week still to come this year is last year's, when that had one.
        assert_eq!(named_period("week 53", now), None);
        // A day still to come is a plan, not history: no period in a sentence,
        // also behind "op"; as a value for `since` it is last year's.
        for sentence in [
            "wacht tot donderdag 24 december en merge dan de pull request",
            "merge het op 24 december",
            "plan de release in op 31 december",
        ] {
            assert!(period_in_question(sentence, now).is_none(), "{sentence}");
        }
        assert_eq!(
            named_period("24 december", now),
            Some((at(2025, 12, 24, 0), at(2025, 12, 25, 0) - 1))
        );
        // In a sentence, a month, a week or a date that names no year is one of
        // the last half year: "in januari" in December is as likely next month.
        for sentence in [
            "wat doen we in januari?",
            "wat deed ik op 3 maart?",
            "we shippen in week 2",
        ] {
            assert!(period_in_question(sentence, now).is_none(), "{sentence}");
        }
        assert!(period_in_question("wat deed ik in januari 2026?", now).is_some());
        assert!(period_in_question("wat deed ik afgelopen januari?", now).is_some());
        assert!(named_period("januari", now).is_some());
        // A month, a year or a weekday alone in a sentence is no period.
        for sentence in [
            "you may run the tests",
            "maandag ga ik verder met de admin",
            "the 2025 report layout",
            "pas de mei release notes aan",
        ] {
            assert!(period_in_question(sentence, now).is_none(), "{sentence}");
        }
        // A quarter, and a day of the month said alone.
        for (question, start, end) in [
            (
                "wat heb ik in het afgelopen kwartaal gedaan?",
                at(2026, 7, 1, 0),
                at(2026, 10, 1, 0) - 1,
            ),
            (
                "what did we do last quarter?",
                at(2026, 7, 1, 0),
                at(2026, 10, 1, 0) - 1,
            ),
            (
                "wat deden we in Q3?",
                at(2026, 7, 1, 0),
                at(2026, 10, 1, 0) - 1,
            ),
            (
                "what did I do on the 12th?",
                at(2026, 12, 12, 0),
                at(2026, 12, 13, 0) - 1,
            ),
            // The 28th of this month is still to come: last month's.
            (
                "wat deed ik op de 28e?",
                at(2026, 11, 28, 0),
                at(2026, 11, 29, 0) - 1,
            ),
        ] {
            let (period, rest) = period_in_question(question, now)
                .unwrap_or_else(|| panic!("no period in {question:?}"));
            assert_eq!(period, (start, end), "{question}");
            assert!(is_period_only(&rest), "{question}: {rest:?}");
        }
        assert_eq!(
            named_period("this quarter", now),
            Some((at(2026, 10, 1, 0), now))
        );
        assert_eq!(
            named_period("q1 2026", now),
            Some((at(2026, 1, 1, 0), at(2026, 4, 1, 0) - 1))
        );
        assert_eq!(
            named_period("derde kwartaal", now),
            Some((at(2026, 7, 1, 0), at(2026, 10, 1, 0) - 1))
        );
        assert_eq!(
            named_period("the 12th", now),
            Some((at(2026, 12, 12, 0), at(2026, 12, 13, 0) - 1))
        );
        assert_eq!(named_period("12", now), None);
        // "The 3rd" in a task is a line or a step, and a quarter of more than
        // half a year back needs its year in a sentence.
        for sentence in [
            "fix the bug on the 3rd line of the header",
            "de 2e stap van het plan faalt",
            "we shippen in Q2",
        ] {
            assert!(period_in_question(sentence, now).is_none(), "{sentence}");
        }
        // How the answer is wanted is no topic.
        let (_, rest) = period_in_question(
            "Wat hebben we vorige week gedaan? Noem de voornaamste onderwerpen, met een datum.",
            now,
        )
        .unwrap();
        assert!(is_period_only(&rest), "{rest:?}");
        // A task that names a period keeps its topic.
        let (_, rest) =
            period_in_question("fix de bug die ik in oktober maakte in de sidebar", now).unwrap();
        assert!(!is_period_only(&rest));
        assert!(rest.contains("sidebar"));
    }

    #[test]
    fn a_question_names_its_period_and_maybe_a_topic() {
        let now = at(2026, 12, 11, 9);
        let (period, rest) = period_in_question("Wat heb ik vorige week gedaan?", now).unwrap();
        assert_eq!(period.0, at(2026, 11, 30, 0));
        assert!(is_period_only(&rest), "{rest}");
        let (_, rest) =
            period_in_question("what did I change in the footer yesterday", now).unwrap();
        assert!(!is_period_only(&rest));
        assert!(rest.contains("footer"));
        assert!(period_in_question("when did I add the footer", now).is_none());
        // "weekly" is no week.
        assert!(period_in_question("the weekly report", now).is_none());
    }

    #[test]
    fn an_open_question_about_a_period_asks_for_all_of_it_in_any_words() {
        let now = at(2026, 12, 11, 9);
        let open = |text: &str| {
            let (_, rest) = period_in_question(text, now).expect(text);
            is_open_period_question(text, &rest)
        };
        // Verbs the frame words do not hold: these got no answer.
        for question in [
            "wat heb ik vorige week uitgespookt?",
            "waar ben ik vorige week mee aan de slag geweest?",
            "welke dingen heb ik in november opgepakt?",
            "wat stond er vorige week op de planning?",
            "what was I up to last month?",
        ] {
            assert!(open(question), "{question}");
        }
        // A task that names a period is no question about it.
        for task in [
            "fix de bug die we vorige week in de parser hebben gemaakt",
            "zoals gisteren besproken: bouw de export",
            "maak de lijst sneller dan vorige maand",
        ] {
            assert!(!open(task), "{task}");
        }
        // Why, when and how ask for something else than what was done.
        for question in [
            "waarom is de test van gisteren rood?",
            "wanneer hebben we vorige week de release gedaan?",
            "how did the import go last week?",
        ] {
            assert!(!open(question), "{question}");
        }
        // A question with a topic of its own is about that topic.
        assert!(!open(
            "wat hebben we vorige week aan de parser van de import voor facturen veranderd?"
        ));
    }
}

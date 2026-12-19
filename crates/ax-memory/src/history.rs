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

/// The local period a word or phrase names: `YYYY-MM-DD`, today/yesterday,
/// this/last week or month (also in Dutch), or "last N days" / "afgelopen N
/// dagen". Weeks start on Monday. `now_ms` is the moment it is relative to.
pub fn named_period(text: &str, now_ms: i64) -> Option<(i64, i64)> {
    use chrono::{Datelike, TimeZone};
    let lower = text.trim().to_lowercase();
    if let Some(start) = parse_since(&lower) {
        return Some((start, start + DAY_MS - 1));
    }
    let today = chrono::Local
        .timestamp_millis_opt(now_ms)
        .single()?
        .date_naive();
    let days = |n: i64| -> Option<(i64, i64)> {
        let start = day_start(today - chrono::Duration::days(n - 1))?;
        Some((start, now_ms))
    };
    if let Some(n) = last_n_days(&lower) {
        return days(n);
    }
    // "3 days ago": that one day, like "yesterday" for one day back.
    if let Some(n) = n_days_ago(&lower) {
        let start = day_start(today - chrono::Duration::days(n))?;
        return Some((start, day_start(today - chrono::Duration::days(n - 1))? - 1));
    }
    let code = PERIODS.iter().find(|(phrase, _)| lower == *phrase)?.1;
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

/// N from "last 3 days", "past 3 days", "afgelopen 3 dagen", "laatste 3 dagen".
fn last_n_days(lower: &str) -> Option<i64> {
    let words: Vec<&str> = lower.split_whitespace().collect();
    match words.as_slice() {
        [first, n, unit]
            if matches!(*first, "last" | "past" | "afgelopen" | "laatste")
                && matches!(*unit, "days" | "dagen" | "day" | "dag") =>
        {
            n.parse::<i64>().ok().filter(|n| (1..=366).contains(n))
        }
        _ => None,
    }
}

/// N from "3 days ago" and "3 dagen geleden": the day N days back.
fn n_days_ago(lower: &str) -> Option<i64> {
    let words: Vec<&str> = lower.split_whitespace().collect();
    match words.as_slice() {
        [n, unit, back]
            if matches!(
                (*unit, *back),
                ("days" | "day", "ago") | ("dagen" | "dag", "geleden")
            ) =>
        {
            n.parse::<i64>().ok().filter(|n| (1..=366).contains(n))
        }
        _ => None,
    }
}

/// Words that only frame a question about past work ("what did I do last
/// week"): without other words the question is about the whole period.
const FRAME_WORDS: &[&str] = &[
    "gedaan",
    "gewerkt",
    "gemaakt",
    "doen",
    "worked",
    "work",
    "doing",
    "happened",
    "gebeurd",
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
];

/// A period named inside a question, and the question's words without it.
/// `None` when the text names no period.
pub fn period_in_question(text: &str, now_ms: i64) -> Option<((i64, i64), String)> {
    let lower = text.to_lowercase();
    // "last 3 days" style first: it has a number in it.
    let words: Vec<&str> = lower.split_whitespace().collect();
    for i in 0..words.len().saturating_sub(2) {
        let phrase = words[i..i + 3].join(" ");
        if let Some(n) = last_n_days(&phrase) {
            let rest = [&words[..i], &words[i + 3..]].concat().join(" ");
            let start = named_period(&format!("last {n} days"), now_ms)?;
            return Some((start, rest));
        }
        if let Some(n) = n_days_ago(&phrase) {
            let rest = [&words[..i], &words[i + 3..]].concat().join(" ");
            let period = named_period(&format!("{n} days ago"), now_ms)?;
            return Some((period, rest));
        }
    }
    for (phrase, _) in PERIODS {
        if let Some(at) = find_phrase(&lower, phrase) {
            let period = named_period(phrase, now_ms)?;
            let rest = format!("{}{}", &lower[..at], &lower[at + phrase.len()..]);
            return Some((period, rest));
        }
    }
    None
}

/// Byte offset of `phrase` in `text` as whole words.
fn find_phrase(text: &str, phrase: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = text[from..].find(phrase) {
        let at = from + found;
        let end = at + phrase.len();
        let before = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after = text[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before && after {
            return Some(at);
        }
        from = end;
    }
    None
}

/// Whether a question has no topic beyond its period: only frame words.
pub fn is_period_only(rest: &str) -> bool {
    significant_words(rest)
        .iter()
        .all(|w| FRAME_WORDS.contains(&w.as_str()))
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
}

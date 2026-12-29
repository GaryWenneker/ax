//! Named cues, tiers, archive search, graph episodes, and consolidation.
//!
//! MCP and the CLI both call [`search`]. Ranking lives here, not in either wrapper.

use std::path::Path;

use sqlx::SqlitePool;

use ax_utils::errors::AxError;

use crate::history::HistoryEntry;
use crate::store::{self, db_err_at, db_err_pub};
use crate::types::{MemoryMatch, MemoryRow, RememberInput};

pub const TIER_EPISODIC: &str = "t1";
pub const TIER_SEMANTIC: &str = "t2";
pub const TIER_ARCHIVE: &str = "t3";

/// A path segment that is compiler or package output, not project source.
pub fn is_build_output_path(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|segment| matches!(segment, "target" | "target-dev" | "node_modules" | "dist"))
}

/// Tier for a memory kind. Turns and file changes are recent (t1) until turn
/// retention archives them; git captures and folder docs stay in the archive.
pub fn tier_for_kind(kind: &str) -> &'static str {
    if kind == crate::turns::TURN_KIND || kind == crate::turns::FILE_CHANGE_KIND {
        TIER_EPISODIC
    } else if kind == "graph_diff"
        || kind == "activity"
        || kind == "git"
        || kind == "policy"
        || kind == crate::folder_sync::DOC_KIND
    {
        TIER_ARCHIVE
    } else {
        TIER_SEMANTIC
    }
}
pub const STATUS_ACTIVE: &str = "active";
pub const STATUS_CANDIDATE: &str = "candidate";
pub const STATUS_REJECTED: &str = "rejected";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    Hot,
    Archive,
    Backup,
}

impl Depth {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "" | "hot" => Ok(Self::Hot),
            "archive" => Ok(Self::Archive),
            "backup" => Ok(Self::Backup),
            other => Err(format!(
                "depth must be hot, archive, or backup, got {other}"
            )),
        }
    }
}

/// One search shape for `ax_recall` and `ax recall`.
#[derive(Debug, Clone)]
pub struct SearchRequest {
    pub query: String,
    pub cue: Option<String>,
    pub id: Option<String>,
    pub depth: Depth,
    pub files: Vec<String>,
    pub limit: usize,
}

impl Default for SearchRequest {
    fn default() -> Self {
        Self {
            query: String::new(),
            cue: None,
            id: None,
            depth: Depth::Hot,
            files: Vec::new(),
            limit: 5,
        }
    }
}

pub fn normalize_cue(raw: &str) -> Option<String> {
    let lower = raw.trim().to_lowercase();
    let mut out = String::new();
    let mut dash = false;
    for c in lower.chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let cue = out.trim_matches('-').to_string();
    if cue.chars().count() >= 2 {
        Some(cue)
    } else {
        None
    }
}

fn is_stop_cue(cue: &str) -> bool {
    matches!(
        cue,
        "the"
            | "a"
            | "an"
            | "and"
            | "or"
            | "of"
            | "in"
            | "on"
            | "to"
            | "for"
            | "with"
            | "is"
            | "are"
            | "de"
            | "het"
            | "een"
            | "en"
            | "van"
            | "voor"
            | "met"
            | "dat"
            | "die"
            | "je"
            | "ik"
    )
}

/// Change verbs, node kinds, and primitive type names. Automatic cues skip
/// these. An explicit trigger is stored even when the word is in this list.
const NOISE_CUES: &[&str] = &[
    "add",
    "added",
    "adding",
    "any",
    "array",
    "bool",
    "boolean",
    "change",
    "changed",
    "changing",
    "char",
    "class",
    "const",
    "create",
    "created",
    "delete",
    "deleted",
    "deleting",
    "enum",
    "f32",
    "f64",
    "field",
    "fix",
    "fixed",
    "float",
    "fn",
    "function",
    "i32",
    "i64",
    "impl",
    "int",
    "integer",
    "interface",
    "method",
    "modify",
    "modified",
    "modifying",
    "module",
    "number",
    "object",
    "parameter",
    "refactor",
    "refactored",
    "remove",
    "removed",
    "removing",
    "rename",
    "renamed",
    "renaming",
    "str",
    "string",
    "struct",
    "trait",
    "type",
    "u32",
    "u64",
    "update",
    "updated",
    "updating",
    "usize",
    "variable",
    "void",
];

const AUTOMATIC_CUE_CAP: i64 = 32;

fn is_noise_cue(cue: &str) -> bool {
    NOISE_CUES.binary_search(&cue).is_ok()
}

const SUGGESTION_CAP: usize = 8;

/// Words that are not useful trigger names. Sorted for binary search.
const SUGGESTION_GLUE: &[&str] = &[
    "about",
    "after",
    "also",
    "asked",
    "because",
    "been",
    "before",
    "but",
    "can",
    "decided",
    "did",
    "does",
    "from",
    "had",
    "has",
    "have",
    "into",
    "just",
    "keep",
    "made",
    "make",
    "not",
    "only",
    "our",
    "over",
    "remember",
    "remembers",
    "should",
    "stay",
    "stays",
    "than",
    "that",
    "then",
    "this",
    "used",
    "user",
    "using",
    "were",
    "when",
    "will",
    "would",
    "your",
];

/// Path segments that are not anchors. Sorted for binary search.
const ANCHOR_SKIP: &[&str] = &[
    "crates",
    "dist",
    "lib",
    "node_modules",
    "src",
    "target",
    "target-dev",
    "test",
    "tests",
];

/// Cue names worth saving as explicit triggers. This function does not store them.
pub fn suggested_triggers(
    title: &str,
    files: &[String],
    prompt: &str,
    already: &[String],
) -> Vec<String> {
    let taken: std::collections::HashSet<String> = already
        .iter()
        .filter_map(|raw| normalize_cue(raw))
        .collect();
    let mut out = Vec::new();
    let mut push = |raw: &str| {
        if out.len() >= SUGGESTION_CAP {
            return;
        }
        let Some(cue) = normalize_cue(raw) else {
            return;
        };
        let len = cue.chars().count();
        if !(4..=40).contains(&len)
            || is_stop_cue(&cue)
            || is_noise_cue(&cue)
            || SUGGESTION_GLUE.binary_search(&cue.as_str()).is_ok()
            || taken.contains(&cue)
            || out.iter().any(|item| item == &cue)
        {
            return;
        }
        out.push(cue);
    };
    for token in title.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        push(token);
    }
    for file in files {
        for segment in file.split(['/', '\\']) {
            let name = segment
                .rsplit_once('.')
                .map(|(stem, _)| stem)
                .unwrap_or(segment)
                .to_lowercase();
            if ANCHOR_SKIP.binary_search(&name.as_str()).is_ok() {
                continue;
            }
            push(&name);
        }
    }
    for token in prompt.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        push(token);
    }
    out
}

fn automatic_cues(text: &str) -> Vec<String> {
    let mut cues = Vec::new();
    let mut push = |raw: &str| {
        let Some(cue) = normalize_cue(raw) else {
            return;
        };
        let len = cue.chars().count();
        if (3..=80).contains(&len) && !is_stop_cue(&cue) && !is_noise_cue(&cue) {
            cues.push(cue);
        }
    };
    push(text);
    for token in text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        push(token);
    }
    cues.sort();
    cues.dedup();
    cues
}

fn cue_tokens(text: &str) -> Vec<String> {
    let mut cues = Vec::new();
    if let Some(whole) = normalize_cue(text) {
        if whole.chars().count() <= 80 {
            cues.push(whole);
        }
    }
    for token in text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        if let Some(cue) = normalize_cue(token) {
            cues.push(cue);
        }
    }
    cues.sort();
    cues.dedup();
    cues
}

/// Rebuild the automatic cues of `memory` and add `triggers`.
///
/// Explicit triggers (`source = 'trigger'`) already stored for the memory are
/// kept: only automatic cues are derived from content, so rewriting a memory
/// never drops the names a user gave it. Triggers go away with the memory.
pub async fn register_cues(
    pool: &SqlitePool,
    memory: &MemoryRow,
    triggers: &[String],
) -> Result<(), AxError> {
    sqlx::query("DELETE FROM memory_cues WHERE memory_id = ? AND source != 'trigger'")
        .bind(&memory.id)
        .execute(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    let mut rows: Vec<(String, &str)> = Vec::new();
    for cue in automatic_cues(&memory.title) {
        rows.push((cue, "title"));
    }
    for tag in &memory.tags {
        for cue in automatic_cues(tag) {
            rows.push((cue, "tag"));
        }
    }
    for file in &memory.files {
        let base = Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file);
        for cue in automatic_cues(base) {
            rows.push((cue, "file"));
        }
        if memory.kind == "graph_diff" {
            continue;
        }
        for name in symbol_names(pool, file).await? {
            for cue in automatic_cues(&name) {
                rows.push((cue, "symbol"));
            }
        }
    }
    for trigger in triggers {
        if let Some(cue) = normalize_cue(trigger) {
            rows.push((cue, "trigger"));
        }
    }
    let overused = overused_automatic_cues(
        pool,
        Some(pool.connect_options().get_filename()),
        &automatic_candidates(&rows),
    )
    .await?;
    retain_fresh_automatic_cues(&mut rows, &overused);
    rows.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(cue_source_rank(a.1).cmp(&cue_source_rank(b.1)))
    });
    rows.dedup_by(|later, earlier| later.0 == earlier.0);
    for (cue, source) in rows {
        sqlx::query(
            "INSERT OR IGNORE INTO memory_cues (cue, memory_id, weight, source) VALUES (?, ?, 1.0, ?)",
        )
        .bind(&cue)
        .bind(&memory.id)
        .bind(source)
        .execute(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    }
    Ok(())
}

fn automatic_candidates(rows: &[(String, &str)]) -> Vec<String> {
    let mut cues: Vec<String> = rows
        .iter()
        .filter(|(_, source)| *source != "trigger")
        .map(|(cue, _)| cue.clone())
        .collect();
    cues.sort();
    cues.dedup();
    cues
}

fn retain_fresh_automatic_cues(rows: &mut Vec<(String, &str)>, overused: &[String]) {
    rows.retain(|(cue, source)| *source == "trigger" || !overused.iter().any(|item| item == cue));
}

async fn overused_automatic_cues<'e, E>(
    executor: E,
    db_path: Option<&Path>,
    cues: &[String],
) -> Result<Vec<String>, AxError>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    if cues.is_empty() {
        return Ok(Vec::new());
    }
    let json = serde_json::to_string(cues).unwrap_or_else(|_| "[]".into());
    sqlx::query_scalar(
        "SELECT cue FROM memory_cues
         WHERE cue IN (SELECT value FROM json_each(?))
         GROUP BY cue
         HAVING COUNT(DISTINCT memory_id) >= ?",
    )
    .bind(json)
    .bind(AUTOMATIC_CUE_CAP)
    .fetch_all(executor)
    .await
    .map_err(|e| db_err_at(db_path, e))
}

/// A named trigger is the user's own word for a memory, so it outranks cues
/// derived from titles, tags, files, and symbols.
fn cue_source_rank(source: &str) -> u8 {
    match source {
        "trigger" => 0,
        "tag" => 1,
        "title" => 2,
        "file" => 3,
        _ => 4,
    }
}

pub async fn cues_for(pool: &SqlitePool, memory_id: &str) -> Result<Vec<String>, AxError> {
    sqlx::query_scalar("SELECT cue FROM memory_cues WHERE memory_id = ? ORDER BY cue")
        .bind(memory_id)
        .fetch_all(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))
}

async fn lookup_cue(
    pool: &SqlitePool,
    cue: &str,
    limit: usize,
) -> Result<Vec<MemoryMatch>, AxError> {
    let Some(cue) = normalize_cue(cue) else {
        return Ok(Vec::new());
    };
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT memory_id FROM memory_cues WHERE cue = ? ORDER BY weight DESC, memory_id LIMIT ?",
    )
    .bind(&cue)
    .bind(limit as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    let mut matches = Vec::new();
    for id in ids {
        if let Some(memory) = store::get(pool, &id).await? {
            if memory.enabled {
                matches.push(MemoryMatch {
                    memory,
                    score: 100.0,
                    why: None,
                });
            }
        }
    }
    Ok(matches)
}

/// Exact cue, id, or hybrid search. Cue and id see every tier. Free text
/// follows `depth`: hot skips the archive, archive is only the archive.
pub async fn search(
    pool: &SqlitePool,
    request: &SearchRequest,
) -> Result<Vec<MemoryMatch>, AxError> {
    let limit = request.limit.max(1);
    if let Some(id) = request.id.as_deref().filter(|id| !id.is_empty()) {
        return Ok(store::get(pool, id)
            .await?
            .filter(|m| m.enabled)
            .map(|memory| MemoryMatch {
                memory,
                score: 1.0,
                why: None,
            })
            .into_iter()
            .collect());
    }
    if let Some(cue) = request.cue.as_deref().filter(|cue| !cue.is_empty()) {
        return lookup_cue(pool, cue, limit).await;
    }
    if request.depth == Depth::Backup {
        return search_backups(pool, &request.query, limit).await;
    }
    let mut matches = store::recall_scoped(
        pool,
        &request.query,
        limit,
        &request.files,
        request.depth == Depth::Archive,
        false,
    )
    .await?;
    if request.depth == Depth::Archive {
        matches = spread_archive(pool, matches, limit).await?;
    }
    Ok(matches)
}

/// Explicit recall, as `ax recall` and `ax_recall` run it.
///
/// With a query it is [`search`], plus the turns that match: preflight never
/// injects a turn, but a person who asks with the words of an earlier request
/// is asking for that turn, and a turn of last week is in neither the
/// injectable set nor the archive. Curated memories come first; turns take up
/// to a third of the answer. `filter` then applies to both.
///
/// Without a query, cue or id, a `filter` that names a session or a turn lists
/// the memories written there, newest first.
pub async fn recall_explicit(
    pool: &SqlitePool,
    request: &SearchRequest,
    filter: &crate::types::MemoryFilter,
) -> Result<Vec<MemoryMatch>, AxError> {
    let limit = request.limit.max(1);
    let named = request.id.as_deref().is_some_and(|id| !id.is_empty())
        || request.cue.as_deref().is_some_and(|cue| !cue.is_empty());
    if !named
        && request.query.trim().is_empty()
        && filter.session.is_none()
        && filter.turn.is_none()
    {
        // No query and no session: a file names what to list.
        let Some(file) = filter.file.as_deref().filter(|f| !f.trim().is_empty()) else {
            return Ok(Vec::new());
        };
        let rows = store::memories_with_file(pool, file, (limit * 20).max(200)).await?;
        let mut matches: Vec<MemoryMatch> = rows
            .into_iter()
            .map(|memory| MemoryMatch {
                memory,
                score: 1.0,
                why: None,
            })
            .collect();
        // Without a kind, the turns that changed the file: the history of a file.
        let rest = crate::types::MemoryFilter {
            file: None,
            kind: filter.kind.clone().or_else(|| Some("turn".into())),
            ..filter.clone()
        };
        store::apply_memory_filter(pool, &mut matches, &rest).await?;
        matches.truncate(limit);
        return Ok(matches);
    }
    if !named && request.query.trim().is_empty() {
        let rows = store::memories_of(
            pool,
            filter.session.as_deref(),
            filter.turn.as_deref(),
            limit,
        )
        .await?;
        let mut matches: Vec<MemoryMatch> = rows
            .into_iter()
            .map(|memory| MemoryMatch {
                memory,
                score: 1.0,
                why: None,
            })
            .collect();
        // The session and turn are answered by the listing itself; the other
        // filters (kind, since, ...) still narrow it.
        let rest = crate::types::MemoryFilter {
            session: None,
            turn: None,
            ..filter.clone()
        };
        store::apply_memory_filter(pool, &mut matches, &rest).await?;
        return Ok(matches);
    }
    // A period or a file narrows a ranking: rank many more first so that the
    // filter still leaves `limit` of them.
    let narrowing = filter.since.is_some()
        || filter.until.is_some()
        || filter.file.is_some()
        || filter.symbol.is_some();
    let mut matches = if narrowing && !named {
        let mut wide = request.clone();
        wide.limit = (limit * 20).clamp(200, 1000);
        search(pool, &wide).await?
    } else {
        search(pool, request).await?
    };
    // A period lists every memory of it that holds the query's words, after the
    // ranked ones.
    if !named && (filter.since.is_some() || filter.until.is_some()) {
        let words: Vec<String> = request
            .query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .take(12)
            .collect();
        if !words.is_empty() {
            let floor = matches.iter().map(|m| m.score).fold(0.0_f64, f64::min);
            for id in store::ids_in_period_holding(pool, &words, filter.since, filter.until, 500)
                .await
                .unwrap_or_default()
            {
                if matches.iter().any(|m| m.memory.id == id) {
                    continue;
                }
                if let Some(memory) = store::get(pool, &id).await? {
                    matches.push(MemoryMatch {
                        memory,
                        score: floor,
                        why: None,
                    });
                }
            }
        }
    }
    store::apply_memory_filter(pool, &mut matches, filter).await?;
    if narrowing && !named {
        matches.truncate(limit);
    }
    if named || request.depth == Depth::Backup {
        return Ok(matches);
    }
    let slots = limit.div_ceil(3);
    // A filter may leave few of the best turns: rank more of them first.
    let mut turns = store::recall_turns(pool, &request.query, (slots * 4).max(40)).await?;
    turns.retain(|turn| !matches.iter().any(|m| m.memory.id == turn.memory.id));
    store::apply_memory_filter(pool, &mut turns, filter).await?;
    turns.truncate(slots);
    matches.truncate(limit - turns.len().min(limit));
    matches.extend(turns);
    // A memory that holds a whole phrase word for word is what was asked for:
    // it comes first, whatever the ranking of its separate words says.
    let phrase = request.query.trim();
    // A commit id is asked for word for word too: the turn and the commit memory name it.
    let commit_id = (7..=40).contains(&phrase.len())
        && phrase.chars().all(|c| c.is_ascii_hexdigit())
        && phrase.chars().any(|c| c.is_ascii_digit());
    if matches!(request.depth, Depth::Hot | Depth::Archive)
        && (commit_id || (phrase.chars().count() >= 12 && phrase.contains(' ')))
    {
        let top = matches.iter().map(|m| m.score).fold(0.0_f64, f64::max);
        let mut first = Vec::new();
        let mut holding = store::ids_holding(pool, phrase, limit)
            .await
            .unwrap_or_default();
        // A full commit id is written short in a turn or a commit memory: the
        // first seven characters are what git prints.
        if commit_id && phrase.len() > 7 {
            for id in store::ids_holding(pool, &phrase[..7], limit)
                .await
                .unwrap_or_default()
            {
                if !holding.contains(&id) {
                    holding.push(id);
                }
            }
        }
        for id in holding {
            let found = match matches.iter().position(|m| m.memory.id == id) {
                Some(at) => Some(matches.remove(at)),
                None => store::get(pool, &id).await?.map(|memory| MemoryMatch {
                    memory,
                    score: top,
                    why: None,
                }),
            };
            first.extend(found);
        }
        store::apply_memory_filter(pool, &mut first, filter).await?;
        first.extend(matches);
        matches = first;
        matches.truncate(limit);
    }
    // A number or id in the query tells memories apart that share every other
    // word: the memories that hold all the query's words come first.
    // Only a short query: a pasted document is not a lookup by number, and one
    // SQL term per word of it would exceed what SQLite accepts.
    const WORDS_MAX: usize = 12;
    let mut words: Vec<String> = Vec::new();
    for word in phrase
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
    {
        if !words.contains(&word) {
            words.push(word);
        }
        if words.len() > WORDS_MAX {
            break;
        }
    }
    if request.depth == Depth::Hot
        && (2..=WORDS_MAX).contains(&words.len())
        && words
            .iter()
            .any(|word| word.chars().any(|c| c.is_ascii_digit()))
    {
        let top = matches.iter().map(|m| m.score).fold(0.0_f64, f64::max);
        let mut first = Vec::new();
        // The ranked answer stands when this extra look fails.
        let holding = store::ids_holding_words(pool, &words, limit)
            .await
            .unwrap_or_default();
        for id in holding {
            let found = match matches.iter().position(|m| m.memory.id == id) {
                Some(at) => Some(matches.remove(at)),
                None => store::get(pool, &id).await?.map(|memory| MemoryMatch {
                    memory,
                    score: top,
                    why: None,
                }),
            };
            first.extend(found);
        }
        store::apply_memory_filter(pool, &mut first, filter).await?;
        first.extend(matches);
        matches = first;
        matches.truncate(limit);
    }
    Ok(matches)
}

/// `matches` as JSON, each with the `sessionId` and `turnId` it was written in
/// when it has them, so a recalled memory leads back to its session and turn.
pub async fn matches_with_origin(
    pool: &SqlitePool,
    matches: &[MemoryMatch],
) -> Result<Vec<serde_json::Value>, AxError> {
    let ids: Vec<String> = matches.iter().map(|m| m.memory.id.clone()).collect();
    let origins = store::origins(pool, &ids).await?;
    Ok(matches
        .iter()
        .map(|m| {
            let mut value = serde_json::to_value(m).unwrap_or(serde_json::Value::Null);
            if let (Some(map), Some((session, turn))) =
                (value.as_object_mut(), origins.get(&m.memory.id))
            {
                if !session.is_empty() {
                    map.insert("sessionId".into(), serde_json::json!(session));
                }
                if !turn.is_empty() {
                    map.insert("turnId".into(), serde_json::json!(turn));
                }
            }
            value
        })
        .collect())
}

async fn search_backups(
    pool: &SqlitePool,
    query: &str,
    limit: usize,
) -> Result<Vec<MemoryMatch>, AxError> {
    let path: Option<String> =
        sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'")
            .fetch_optional(pool)
            .await
            .map_err(|e| db_err_pub(pool, e))?;
    let Some(db_path) = path.filter(|p| !p.is_empty()) else {
        return Ok(Vec::new());
    };
    let Some(root) = std::path::Path::new(&db_path)
        .parent()
        .and_then(|p| p.parent())
    else {
        return Ok(Vec::new());
    };
    let dir = root.join(".ax").join("backups").join("memory");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let q = query.to_ascii_lowercase();
    let terms: Vec<&str> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 3)
        .collect();
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let mut hits = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext != "zst" && ext != "jsonl" {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let plain = if ext == "zst" {
            match zstd::decode_all(bytes.as_slice()) {
                Ok(b) => b,
                Err(_) => continue,
            }
        } else {
            bytes
        };
        let Ok(text) = String::from_utf8(plain) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(row) = serde_json::from_str::<crate::types::MemoryRow>(line) else {
                continue;
            };
            let hay =
                format!("{} {} {}", row.title, row.body, row.tags.join(" ")).to_ascii_lowercase();
            if terms.iter().any(|t| hay.contains(t)) {
                hits.push(MemoryMatch {
                    memory: row,
                    score: 1.0,
                    why: Some(crate::fusion::WhyRecalled {
                        signals: vec!["backup".into()],
                        matched_terms: terms.iter().map(|s| (*s).to_string()).collect(),
                        anchors: vec![],
                        graph_path: vec![],
                    }),
                });
                if hits.len() >= limit {
                    return Ok(hits);
                }
            }
        }
    }
    Ok(hits)
}

async fn spread_archive(
    pool: &SqlitePool,
    mut matches: Vec<MemoryMatch>,
    limit: usize,
) -> Result<Vec<MemoryMatch>, AxError> {
    let seeds: Vec<(String, f64)> = matches
        .iter()
        .map(|hit| (hit.memory.id.clone(), hit.score))
        .collect();
    let mut seen: std::collections::BTreeSet<String> =
        seeds.iter().map(|(id, _)| id.clone()).collect();
    for (id, score) in seeds {
        if matches.len() >= limit {
            break;
        }
        let mut extra = link_neighbors(pool, &id).await?;
        extra.extend(file_neighbors(pool, &id).await?);
        extra.extend(symbol_neighbors(pool, &id).await?);
        for neighbor in extra {
            if matches.len() >= limit || !seen.insert(neighbor.clone()) {
                continue;
            }
            if let Some(memory) = store::get(pool, &neighbor).await? {
                if memory.enabled {
                    matches.push(MemoryMatch {
                        memory,
                        score: (score * 0.5).max(1.0),
                        why: None,
                    });
                }
            }
        }
    }
    Ok(matches)
}

async fn link_neighbors(pool: &SqlitePool, id: &str) -> Result<Vec<String>, AxError> {
    sqlx::query_scalar(
        "SELECT to_id FROM memory_links WHERE from_id = ?
         UNION SELECT from_id FROM memory_links WHERE to_id = ?",
    )
    .bind(id)
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))
}

async fn file_neighbors(pool: &SqlitePool, id: &str) -> Result<Vec<String>, AxError> {
    let files_json: Option<String> = sqlx::query_scalar("SELECT files FROM memories WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    let files: Vec<String> =
        serde_json::from_str(&files_json.unwrap_or_else(|| "[]".into())).unwrap_or_default();
    let mut ids = Vec::new();
    for file in files {
        // memory_files (schema 50) is indexed on path; json_each over every
        // memory took 0.8 s per file at 428k memories.
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT m.id FROM memory_files AS mf
             JOIN memories AS m ON m.id = mf.memory_id
             WHERE m.enabled = 1 AND m.id != ? AND mf.path = ?",
        )
        .bind(id)
        .bind(&file)
        .fetch_all(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
        ids.extend(rows);
    }
    Ok(ids)
}

async fn symbol_neighbors(pool: &SqlitePool, id: &str) -> Result<Vec<String>, AxError> {
    sqlx::query_scalar(
        "SELECT DISTINCT other.memory_id
         FROM memory_cues AS mine
         JOIN memory_cues AS other
           ON other.cue = mine.cue AND other.memory_id != mine.memory_id
         WHERE mine.memory_id = ? AND mine.source = 'symbol'",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))
}

pub async fn prompt_cues(
    pool: &SqlitePool,
    prompt: &str,
    limit: usize,
) -> Result<Vec<MemoryMatch>, AxError> {
    let tokens: Vec<String> = cue_tokens(prompt)
        .into_iter()
        .filter(|token| token.chars().count() >= 3 && !is_stop_cue(token))
        .take(32)
        .collect();
    if tokens.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let json = serde_json::to_string(&tokens).unwrap_or_else(|_| "[]".into());
    let rows: Vec<(String, String, String)> = sqlx::query_as(concat!(
        "SELECT c.memory_id, c.source, c.cue FROM memory_cues c
         JOIN memories m ON m.id = c.memory_id
         WHERE c.cue IN (SELECT value FROM json_each(?))
           AND m.enabled = 1
           AND m.tier IN ('t1', 't2')
           AND COALESCE(m.status, 'active') = 'active'
           AND m.kind NOT IN ",
        crate::types::recall_only_kinds_sql!()
    ))
    .bind(&json)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    // Count only hot/active memories so a large archive cue table does not
    // dominate document-frequency work on the preflight path.
    let counts: Vec<(String, i64)> = sqlx::query_as(concat!(
        "SELECT c.cue, COUNT(DISTINCT c.memory_id) FROM memory_cues c
         JOIN memories m ON m.id = c.memory_id
         WHERE c.cue IN (SELECT value FROM json_each(?))
           AND m.enabled = 1
           AND m.tier IN ('t1', 't2')
           AND COALESCE(m.status, 'active') = 'active'
           AND m.kind NOT IN ",
        crate::types::recall_only_kinds_sql!(),
        "
         GROUP BY c.cue"
    ))
    .bind(&json)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    let mut document_frequency = std::collections::BTreeMap::new();
    for (cue, count) in counts {
        document_frequency.insert(cue, count);
    }
    // Per memory: its best score and the cue (with its source) that gave it.
    let mut best = std::collections::BTreeMap::<String, (f64, String, String)>::new();
    for (id, source, cue) in rows {
        let score = cue_match_score(&source, document_frequency.get(&cue).copied().unwrap_or(1));
        best.entry(id)
            .and_modify(|current| {
                if score > current.0 {
                    *current = (score, source.clone(), cue.clone());
                }
            })
            .or_insert((score, source, cue));
    }
    let mut ranked: Vec<(String, (f64, String, String))> = best.into_iter().collect();
    ranked.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0).then(a.0.cmp(&b.0)));
    ranked.truncate(limit);
    let mut hits = Vec::new();
    for (id, (score, source, cue)) in ranked {
        if let Some(memory) = store::get(pool, &id).await? {
            if memory.enabled && injectable(&memory) {
                hits.push(MemoryMatch {
                    memory,
                    score,
                    // `cue:trigger` tells preflight's relevance gate the prompt
                    // named this memory on purpose (see [`is_trigger_hit`]).
                    why: Some(crate::fusion::WhyRecalled {
                        signals: vec![format!("cue:{source}")],
                        matched_terms: vec![cue],
                        ..Default::default()
                    }),
                });
            }
        }
    }
    Ok(hits)
}

/// Whether the prompt named this memory by one of its trigger cues: such a
/// hit is always sent, whatever a relevance score says.
pub fn is_trigger_hit(hit: &MemoryMatch) -> bool {
    hit.why
        .as_ref()
        .is_some_and(|why| why.signals.iter().any(|s| s == "cue:trigger"))
}

fn cue_match_score(source: &str, document_frequency: i64) -> f64 {
    let weight = match source {
        "trigger" => 1_000_000.0,
        "tag" => 100_000.0,
        "title" => 10_000.0,
        "file" => 1_000.0,
        _ => 100.0,
    };
    // The cap keeps a rare title from outranking an explicit trigger.
    weight / (1.0 + document_frequency.clamp(1, 9) as f64)
}

fn injectable(memory: &MemoryRow) -> bool {
    memory.enabled
        && memory.kind != crate::turns::TURN_KIND
        && memory.kind != crate::folder_sync::DOC_KIND
        && memory.kind != "graph_diff"
        && memory.kind != "activity"
        && memory.kind != "file_change"
        && !memory.title.starts_with("Candidate:")
}

pub fn memory_is_foreign(source: &str, tags: &[String], files: &[String]) -> bool {
    let source = source.trim().to_ascii_lowercase();
    source == "foreign"
        || source == "blossom"
        || tags
            .iter()
            .any(|tag| tag.trim().eq_ignore_ascii_case("blossom"))
        || files.iter().any(|path| {
            path.split(['/', '\\'])
                .any(|segment| segment.eq_ignore_ascii_case("blossom"))
        })
}

pub async fn is_injectable(pool: &SqlitePool, id: &str) -> Result<bool, AxError> {
    let row: Option<(String, String, String, String)> = sqlx::query_as(
        "SELECT tier, COALESCE(status, 'active'), kind, title
         FROM memories WHERE id = ? AND enabled = 1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    Ok(row
        .map(|(tier, status, kind, title)| {
            tier != TIER_ARCHIVE
                && status == STATUS_ACTIVE
                && kind != crate::turns::TURN_KIND
                && kind != crate::folder_sync::DOC_KIND
                && kind != "graph_diff"
                && kind != "activity"
                && kind != "file_change"
                && !title.starts_with("Candidate:")
        })
        .unwrap_or(false))
}

pub async fn stamp_memory(
    pool: &SqlitePool,
    id: &str,
    kind: &str,
    model: &str,
) -> Result<(), AxError> {
    let tier = tier_for_kind(kind);
    crate::store::retry_locked(|| {
        sqlx::query(
            "UPDATE memories SET tier = ?, embedding_model = ?, status = COALESCE(NULLIF(status, ''), 'active') WHERE id = ?",
        )
        .bind(tier)
        .bind(model)
        .bind(id)
        .execute(pool)
    })
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    if tier == TIER_ARCHIVE {
        index_archive_vector(pool, id).await?;
    }
    Ok(())
}

async fn ensure_vec_table(pool: &SqlitePool) -> Result<(), AxError> {
    sqlx::query("CREATE VIRTUAL TABLE IF NOT EXISTS memory_vec USING vec0(embedding float[256])")
        .execute(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS memory_vec_map (memory_id TEXT PRIMARY KEY, rowid INTEGER NOT NULL)",
    )
    .execute(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_memory_vec_map_rowid ON memory_vec_map(rowid)")
        .execute(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    Ok(())
}

fn embedding_json(values: &[f32]) -> String {
    let parts: Vec<String> = values.iter().map(|v| format!("{v:.6}")).collect();
    format!("[{}]", parts.join(","))
}

pub async fn index_archive_vector(pool: &SqlitePool, id: &str) -> Result<(), AxError> {
    let row: Option<(Vec<u8>, String)> = sqlx::query_as(
        "SELECT embedding, embedding_model FROM memories WHERE id = ? AND embedding IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    let Some((blob, model)) = row else {
        return Ok(());
    };
    let (_, active) = crate::embed::embed_labeled("ax");
    if model != active {
        let existing: Option<i64> =
            match sqlx::query_scalar("SELECT rowid FROM memory_vec_map WHERE memory_id = ?")
                .bind(id)
                .fetch_optional(pool)
                .await
            {
                Ok(row) => row,
                Err(error) if error.to_string().contains("no such table") => None,
                Err(error) => return Err(db_err_pub(pool, error)),
            };
        if let Some(rowid) = existing {
            sqlx::query("DELETE FROM memory_vec WHERE rowid = ?")
                .bind(rowid)
                .execute(pool)
                .await
                .map_err(|e| db_err_pub(pool, e))?;
            sqlx::query("DELETE FROM memory_vec_map WHERE memory_id = ?")
                .bind(id)
                .execute(pool)
                .await
                .map_err(|e| db_err_pub(pool, e))?;
        }
        return Ok(());
    }
    let Some(vector) = crate::embed::blob_to_embedding(&blob) else {
        return Ok(());
    };
    if vector.len() != crate::embed::EMBED_DIM {
        return Ok(());
    }
    ensure_vec_table(pool).await?;
    // last_insert_rowid() is per connection, so the insert and the read share one.
    let mut conn = pool.acquire().await.map_err(|e| db_err_pub(pool, e))?;
    let existing: Option<i64> =
        sqlx::query_scalar("SELECT rowid FROM memory_vec_map WHERE memory_id = ?")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(|e| db_err_pub(pool, e))?;
    if let Some(rowid) = existing {
        sqlx::query("DELETE FROM memory_vec WHERE rowid = ?")
            .bind(rowid)
            .execute(&mut *conn)
            .await
            .map_err(|e| db_err_pub(pool, e))?;
    }
    sqlx::query("INSERT INTO memory_vec(embedding) VALUES (?)")
        .bind(embedding_json(&vector))
        .execute(&mut *conn)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    let rowid: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *conn)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    sqlx::query(
        "INSERT INTO memory_vec_map (memory_id, rowid) VALUES (?, ?)
         ON CONFLICT(memory_id) DO UPDATE SET rowid = excluded.rowid",
    )
    .bind(id)
    .bind(rowid)
    .execute(&mut *conn)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    Ok(())
}

/// Resolves vec0 rowids to archived memories, driven from the map so the tier index cannot
/// turn every hit into a walk over the whole archive.
#[doc(hidden)]
pub const ARCHIVE_HIT_SQL: &str = "SELECT map.rowid, m.id, m.embedding_model, m.embedding
     FROM json_each(?) hit
     CROSS JOIN memory_vec_map map INDEXED BY idx_memory_vec_map_rowid ON map.rowid = hit.value
     CROSS JOIN memories m ON m.id = map.memory_id
     WHERE m.enabled = 1 AND m.tier = 't3' AND m.embedding IS NOT NULL";

pub async fn knn(pool: &SqlitePool, query: &str, limit: usize) -> Result<Vec<String>, AxError> {
    let (vector, active) = crate::embed::embed_labeled(query);
    if vector.iter().all(|v| *v == 0.0) {
        return Ok(Vec::new());
    }
    ensure_vec_table(pool).await?;
    let rowids: Vec<i64> =
        sqlx::query_scalar("SELECT rowid FROM memory_vec WHERE embedding MATCH ? AND k = ?")
            .bind(embedding_json(&vector))
            .bind(limit.max(1) as i64)
            .fetch_all(pool)
            .await
            .map_err(|e| db_err_pub(pool, e))?;
    let rowid_list = format!(
        "[{}]",
        rowids
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    );
    let hits: std::collections::HashMap<i64, (String, String, Vec<u8>)> =
        sqlx::query_as::<_, (i64, String, String, Vec<u8>)>(ARCHIVE_HIT_SQL)
            .bind(rowid_list)
            .fetch_all(pool)
            .await
            .map_err(|e| db_err_pub(pool, e))?
            .into_iter()
            .map(|(rowid, id, model, blob)| (rowid, (id, model, blob)))
            .collect();
    Ok(rowids
        .iter()
        .filter_map(|rowid| hits.get(rowid))
        .filter(|(_, model, blob)| {
            model == active
                && crate::embed::blob_to_embedding(blob).is_some_and(|stored| {
                    crate::embed::cosine(&vector, &stored) > crate::embed::MIN_VECTOR_SIMILARITY
                })
        })
        .map(|(id, _, _)| id.clone())
        .collect())
}

pub async fn demote_turn(pool: &SqlitePool, id: &str) -> Result<(), AxError> {
    sqlx::query("UPDATE memories SET tier = ? WHERE id = ? AND kind = ?")
        .bind(TIER_ARCHIVE)
        .bind(id)
        .bind(crate::turns::TURN_KIND)
        .execute(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    index_archive_vector(pool, id).await
}

pub async fn confirm_memory(pool: &SqlitePool, id: &str) -> Result<bool, AxError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let result = sqlx::query(
        "UPDATE memories SET status = ?, confidence = 1.0, updated_at = ?
         WHERE id = ? AND (status = ? OR (status = ? AND source = 'consolidation'))",
    )
    .bind(STATUS_ACTIVE)
    .bind(now)
    .bind(id)
    .bind(STATUS_CANDIDATE)
    .bind(STATUS_REJECTED)
    .execute(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    sqlx::query(
        "UPDATE memory_links SET kind = 'supersedes' WHERE from_id = ? AND kind = 'revoked_supersedes'",
    )
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    Ok(result.rows_affected() > 0)
}

pub async fn consolidate(_pool: &SqlitePool) -> Result<usize, AxError> {
    // A turn or commit that contains "because" or "decided" is not a decision.
    // Decisions are stored only when a person confirms one.
    Ok(0)
}

type GraphSymbolRow = (String, String, String, String, Option<String>);

async fn connection_db_path(conn: &mut sqlx::SqliteConnection) -> Option<std::path::PathBuf> {
    let file: Result<Option<String>, sqlx::Error> =
        sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'")
            .fetch_optional(&mut *conn)
            .await;
    file.ok()
        .flatten()
        .filter(|text| !text.is_empty())
        .map(std::path::PathBuf::from)
}

/// What makes a symbol "changed": name, kind, file and signature. Line numbers are
/// left out so that inserting a line above a symbol does not count as a change.
fn graph_fingerprint(name: &str, kind: &str, file_path: &str, signature: &str) -> String {
    format!("{name}|{kind}|{file_path}|{signature}")
}

/// Fingerprints stored before line numbers were dropped end in `|<start>|<end>`.
/// Such a fingerprint matches when the part before those numbers is the current one.
fn same_fingerprint(stored: &str, current: &str) -> bool {
    if stored == current {
        return true;
    }
    let Some(rest) = stored.strip_prefix(current) else {
        return false;
    };
    let mut parts = rest.split('|');
    parts.next() == Some("")
        && matches!(
            (parts.next(), parts.next(), parts.next()),
            (Some(a), Some(b), None)
                if !a.is_empty() && !b.is_empty()
                    && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit() || c == b'-')
        )
}

/// Record a graph_diff episode for each symbol that was added, changed or removed
/// since the last call, and remember the current fingerprints.
///
/// The stored fingerprints are read in one query; only rows whose fingerprint
/// differs are written.
pub async fn capture_graph_episodes_on(
    conn: &mut sqlx::SqliteConnection,
) -> Result<usize, AxError> {
    let db_path = connection_db_path(conn).await;
    let nodes: Vec<GraphSymbolRow> =
        sqlx::query_as("SELECT id, name, kind, file_path, signature FROM nodes")
            .fetch_all(&mut *conn)
            .await
            .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    let state: std::collections::HashMap<String, String> = sqlx::query_as::<_, (String, String)>(
        "SELECT symbol_id, fingerprint FROM graph_symbol_state",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|e| db_err_at(db_path.as_deref(), e))?
    .into_iter()
    .collect();
    let known = state.len();
    let mut written = 0usize;
    for (id, name, kind, file_path, signature) in nodes {
        let fingerprint =
            graph_fingerprint(&name, &kind, &file_path, &signature.unwrap_or_default());
        let previous = state.get(&id);
        if previous.is_some_and(|old| old == &fingerprint) {
            continue;
        }
        let change = match previous {
            None if known == 0 => None,
            None => Some("added"),
            Some(old) if same_fingerprint(old, &fingerprint) => None,
            Some(_) => Some("changed"),
        };
        if let Some(change) = change {
            if !is_build_output_path(&file_path) {
                write_graph_episode(
                    &mut *conn,
                    &id,
                    change,
                    &name,
                    &kind,
                    &file_path,
                    &fingerprint,
                )
                .await?;
                written += 1;
            }
        }
        sqlx::query(
            "INSERT INTO graph_symbol_state (symbol_id, fingerprint) VALUES (?, ?)
             ON CONFLICT(symbol_id) DO UPDATE SET fingerprint = excluded.fingerprint",
        )
        .bind(&id)
        .bind(&fingerprint)
        .execute(&mut *conn)
        .await
        .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    }
    if known == 0 {
        return Ok(0);
    }
    let removed: Vec<(String, String)> = sqlx::query_as(
        "SELECT symbol_id, fingerprint FROM graph_symbol_state
         WHERE symbol_id NOT IN (SELECT id FROM nodes)",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    for (id, fingerprint) in removed {
        let mut parts = fingerprint.split('|');
        let name = parts.next().unwrap_or(id.as_str()).to_string();
        let kind = parts.next().unwrap_or("symbol").to_string();
        let file_path = parts.next().unwrap_or("").to_string();
        if !is_build_output_path(&file_path) {
            write_graph_episode(
                &mut *conn,
                &id,
                "removed",
                &name,
                &kind,
                &file_path,
                &fingerprint,
            )
            .await?;
            written += 1;
        }
        sqlx::query("DELETE FROM graph_symbol_state WHERE symbol_id = ?")
            .bind(&id)
            .execute(&mut *conn)
            .await
            .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    }
    Ok(written)
}

/// Forget the stored fingerprints. The next capture stores those of the present graph and records
/// nothing, as on a new index.
pub async fn forget_graph_state(pool: &SqlitePool) -> Result<(), AxError> {
    sqlx::query("DELETE FROM graph_symbol_state")
        .execute(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    Ok(())
}

pub async fn capture_graph_episodes(pool: &SqlitePool) -> Result<usize, AxError> {
    // The vector table is created outside the transaction. sqlite-vec rejects that
    // create inside an open write transaction.
    ensure_vec_table(pool).await?;
    // sqlx's Transaction rolls back when it is dropped, so a cancelled capture
    // never returns its pooled connection with the transaction still open.
    // The capture reads `nodes` before it writes; a deferred transaction could
    // not upgrade to the write lock while another connection writes and would
    // fail with "database is locked" at once. BEGIN IMMEDIATE waits instead.
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    let written = capture_graph_episodes_on(&mut tx).await?;
    tx.commit().await.map_err(|e| db_err_pub(pool, e))?;
    Ok(written)
}

/// Episodes already written under one base id: the base itself and its
/// `base-N` copies. A range on the primary key, not `LIKE 'base-%'`: `LIKE`
/// cannot use the BINARY index, so it scanned every memory once per changed
/// symbol and made a large sync take minutes (`-` is 0x2D, `.` is 0x2E).
const EARLIER_EPISODES_SQL: &str =
    "SELECT COUNT(*) FROM memories WHERE id = ?1 OR (id >= ?2 AND id < ?3)";

async fn write_graph_episode(
    conn: &mut sqlx::SqliteConnection,
    symbol_id: &str,
    change: &str,
    name: &str,
    kind: &str,
    file_path: &str,
    fingerprint: &str,
) -> Result<(), AxError> {
    let db_path = connection_db_path(conn).await;
    let base = format!(
        "graph-{}",
        stable_id(&format!("{symbol_id}|{change}|{fingerprint}"))
    );
    let earlier: i64 = sqlx::query_scalar(EARLIER_EPISODES_SQL)
        .bind(&base)
        .bind(format!("{base}-"))
        .bind(format!("{base}."))
        .fetch_one(&mut *conn)
        .await
        .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    let memory_id = if earlier == 0 {
        base
    } else {
        format!("{base}-{}", earlier + 1)
    };
    let title = format!("{change} {kind} {name}");
    let body = crate::turns::redact_secrets(&format!(
        "{change} symbol {name} ({kind}) in {file_path}. Fingerprint {fingerprint}."
    ));
    let tags = vec![change.to_string(), name.to_string()];
    let files = if file_path.is_empty() {
        Vec::new()
    } else {
        vec![file_path.to_string()]
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let (vector, model) =
        crate::embed::embed_labeled(&format!("{title} {body} {}", tags.join(" ")));
    let embedding = crate::embed::embedding_to_blob(&vector);
    let tags_json = serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into());
    let files_json = serde_json::to_string(&files).unwrap_or_else(|_| "[]".into());
    sqlx::query(
        r#"INSERT INTO memories (id, kind, title, body, tags, files, confidence, source, created_at, updated_at, embedding, enabled)
           VALUES (?, 'graph_diff', ?, ?, ?, ?, 1.0, 'graph-sync', ?, ?, ?, 1)"#,
    )
    .bind(&memory_id)
    .bind(&title)
    .bind(&body)
    .bind(&tags_json)
    .bind(&files_json)
    .bind(now)
    .bind(now)
    .bind(&embedding)
    .execute(&mut *conn)
    .await
    .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    sqlx::query(
        "UPDATE memories SET tier = ?, embedding_model = ?, status = COALESCE(NULLIF(status, ''), 'active') WHERE id = ?",
    )
    .bind(tier_for_kind("graph_diff"))
    .bind(model)
    .bind(&memory_id)
    .execute(&mut *conn)
    .await
    .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    index_episode_vector(&mut *conn, &memory_id, &vector).await?;
    let row = MemoryRow {
        id: memory_id,
        kind: "graph_diff".into(),
        title,
        body,
        tags,
        files,
        confidence: 1.0,
        source: "graph-sync".into(),
        enabled: true,
        created_at: now,
        updated_at: now,
        tier: tier_for_kind("graph_diff").into(),
    };
    crate::store::write_derived_columns(&mut *conn, &row)
        .await
        .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    register_cues_on(&mut *conn, &row).await?;
    Ok(())
}

async fn index_episode_vector(
    conn: &mut sqlx::SqliteConnection,
    id: &str,
    vector: &[f32],
) -> Result<(), AxError> {
    let db_path = connection_db_path(conn).await;
    if vector.len() != crate::embed::EMBED_DIM {
        return Ok(());
    }
    let existing: Option<i64> =
        sqlx::query_scalar("SELECT rowid FROM memory_vec_map WHERE memory_id = ?")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    if let Some(rowid) = existing {
        sqlx::query("DELETE FROM memory_vec WHERE rowid = ?")
            .bind(rowid)
            .execute(&mut *conn)
            .await
            .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    }
    sqlx::query("INSERT INTO memory_vec(embedding) VALUES (?)")
        .bind(embedding_json(vector))
        .execute(&mut *conn)
        .await
        .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    let rowid: i64 = sqlx::query_scalar("SELECT last_insert_rowid()")
        .fetch_one(&mut *conn)
        .await
        .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    sqlx::query(
        "INSERT INTO memory_vec_map (memory_id, rowid) VALUES (?, ?)
         ON CONFLICT(memory_id) DO UPDATE SET rowid = excluded.rowid",
    )
    .bind(id)
    .bind(rowid)
    .execute(&mut *conn)
    .await
    .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    Ok(())
}

async fn register_cues_on(
    conn: &mut sqlx::SqliteConnection,
    memory: &MemoryRow,
) -> Result<(), AxError> {
    let db_path = connection_db_path(conn).await;
    sqlx::query("DELETE FROM memory_cues WHERE memory_id = ? AND source != 'trigger'")
        .bind(&memory.id)
        .execute(&mut *conn)
        .await
        .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    let mut rows: Vec<(String, &str)> = Vec::new();
    for cue in automatic_cues(&memory.title) {
        rows.push((cue, "title"));
    }
    for tag in &memory.tags {
        for cue in automatic_cues(tag) {
            rows.push((cue, "tag"));
        }
    }
    for file in &memory.files {
        let base = Path::new(file)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(file);
        for cue in automatic_cues(base) {
            rows.push((cue, "file"));
        }
        if memory.kind != "graph_diff" {
            let names: Vec<String> = sqlx::query_scalar(
                "SELECT DISTINCT name FROM nodes
                 WHERE file_path = ? OR file_path LIKE '%/' || ? OR ? LIKE '%/' || file_path",
            )
            .bind(file)
            .bind(file)
            .bind(file)
            .fetch_all(&mut *conn)
            .await
            .map_err(|e| db_err_at(db_path.as_deref(), e))?;
            for name in names {
                for cue in automatic_cues(&name) {
                    rows.push((cue, "symbol"));
                }
            }
        }
    }
    let overused =
        overused_automatic_cues(&mut *conn, db_path.as_deref(), &automatic_candidates(&rows))
            .await?;
    retain_fresh_automatic_cues(&mut rows, &overused);
    rows.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(cue_source_rank(a.1).cmp(&cue_source_rank(b.1)))
    });
    rows.dedup_by(|later, earlier| later.0 == earlier.0);
    for (cue, source) in rows {
        sqlx::query(
            "INSERT OR IGNORE INTO memory_cues (cue, memory_id, weight, source) VALUES (?, ?, 1.0, ?)",
        )
        .bind(&cue)
        .bind(&memory.id)
        .bind(source)
        .execute(&mut *conn)
        .await
        .map_err(|e| db_err_at(db_path.as_deref(), e))?;
    }
    Ok(())
}

pub async fn capture_activity_engrams(pool: &SqlitePool) -> Result<usize, AxError> {
    let exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'ax_activity_event'",
    )
    .fetch_one(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    if exists == 0 {
        return Ok(0);
    }
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT event_id, operation, summary, timestamp_ms FROM ax_activity_event
         WHERE operation IN ('memory','policy','ship','sync','remember','recall')
            OR operation LIKE 'memory%' OR operation LIKE 'policy%'
            OR operation LIKE 'ship%' OR operation LIKE 'sync%'
         ORDER BY timestamp_ms DESC LIMIT 100",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    let mut written = 0usize;
    for (event_id, operation, summary, _at) in rows {
        if operation.contains("token") {
            continue;
        }
        let memory_id = format!("activity-{event_id}");
        let existing = store::get(pool, &memory_id).await?;
        if existing.is_some() {
            continue;
        }
        store::remember_with_id(
            pool,
            memory_id,
            RememberInput {
                title: format!("{operation}: {summary}"),
                body: summary,
                kind: Some("activity".into()),
                tags: vec![operation],
                files: vec![],
                source: Some("activity".into()),
            },
        )
        .await?;
        written += 1;
    }
    Ok(written)
}

pub async fn archive_history(
    pool: &SqlitePool,
    text: &str,
    since_ms: Option<i64>,
) -> Result<Vec<HistoryEntry>, AxError> {
    let request = SearchRequest {
        query: text.to_string(),
        depth: Depth::Archive,
        limit: 20,
        ..SearchRequest::default()
    };
    let matches = search(pool, &request).await?;
    let mut entries = Vec::new();
    for hit in matches {
        if since_ms.is_some_and(|since| hit.memory.created_at < since) {
            continue;
        }
        entries.push(HistoryEntry {
            at_ms: hit.memory.created_at,
            kind: hit.memory.kind,
            id: hit.memory.id,
            title: hit.memory.title,
            outcome: Some(hit.memory.body.chars().take(600).collect()),
            files: hit.memory.files,
            commits: vec![],
            commits_after: Vec::new(),
            request_id: None,
        });
    }
    Ok(entries)
}

fn stable_id(input: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in input.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Rewrites rows left on an older embedding model, then indexes archive rows
/// that have no vector yet. Sync calls this after consolidation.
/// Drop the archive vector index and build it again from stored embeddings.
pub async fn rebuild_vector_index(pool: &SqlitePool) -> Result<usize, AxError> {
    sqlx::query("DROP TABLE IF EXISTS memory_vec_map")
        .execute(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    sqlx::query("DROP TABLE IF EXISTS memory_vec")
        .execute(pool)
        .await
        .map_err(|e| db_err_pub(pool, e))?;
    ensure_vec_table(pool).await?;
    let (_, active) = crate::embed::embed_labeled("ax");
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM memories
         WHERE tier = 't3' AND enabled = 1 AND embedding IS NOT NULL AND embedding_model = ?",
    )
    .bind(active)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    for id in &ids {
        index_archive_vector(pool, id).await?;
    }
    Ok(ids.len())
}

/// Rewrites every row that is not on the active hash model, in one call.
/// Database open does not call this.
pub async fn reembed_all_foreign(pool: &SqlitePool) -> Result<usize, AxError> {
    let (_, active) = crate::embed::embed_labeled("ax");
    let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT id, title, body, COALESCE(tags, '[]'), COALESCE(tier, 't2')
         FROM memories WHERE COALESCE(embedding_model, '') != ?",
    )
    .bind(active)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    let mut updated = 0usize;
    for (id, title, body, tags, tier) in rows {
        let (vector, model) = crate::embed::embed_labeled(&format!("{title} {body} {tags}"));
        sqlx::query("UPDATE memories SET embedding = ?, embedding_model = ? WHERE id = ?")
            .bind(crate::embed::embedding_to_blob(&vector))
            .bind(model)
            .bind(&id)
            .execute(pool)
            .await
            .map_err(|e| db_err_pub(pool, e))?;
        if tier == TIER_ARCHIVE {
            index_archive_vector(pool, &id).await?;
        }
        updated += 1;
    }
    Ok(updated)
}

pub async fn reembed_stale(pool: &SqlitePool, limit: usize) -> Result<usize, AxError> {
    let limit = limit.max(1) as i64;
    let (_, active) = crate::embed::embed_labeled("ax");
    let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT id, title, body, COALESCE(tags, '[]'), COALESCE(tier, 't2')
         FROM memories WHERE embedding_model != ? AND enabled = 1 LIMIT ?",
    )
    .bind(active)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    let mut updated = 0usize;
    for (id, title, body, tags, tier) in rows {
        let (vector, model) = crate::embed::embed_labeled(&format!("{title} {body} {tags}"));
        sqlx::query("UPDATE memories SET embedding = ?, embedding_model = ? WHERE id = ?")
            .bind(crate::embed::embedding_to_blob(&vector))
            .bind(model)
            .bind(&id)
            .execute(pool)
            .await
            .map_err(|e| db_err_pub(pool, e))?;
        if tier == TIER_ARCHIVE {
            index_archive_vector(pool, &id).await?;
        }
        updated += 1;
    }
    ensure_vec_table(pool).await?;
    let missing: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM memories
         WHERE tier = 't3' AND enabled = 1 AND embedding IS NOT NULL AND embedding_model = ?
           AND id NOT IN (SELECT memory_id FROM memory_vec_map)
         LIMIT ?",
    )
    .bind(active)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    for id in missing {
        index_archive_vector(pool, &id).await?;
    }
    Ok(updated)
}

async fn symbol_names(pool: &SqlitePool, file: &str) -> Result<Vec<String>, AxError> {
    sqlx::query_scalar(
        "SELECT DISTINCT name FROM nodes
         WHERE file_path = ? OR file_path LIKE '%/' || ? OR ? LIKE '%/' || file_path",
    )
    .bind(file)
    .bind(file)
    .bind(file)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))
}

/// Memory ids whose cue set contains a symbol defined in one of the open files.
pub async fn memory_ids_for_symbols(
    pool: &SqlitePool,
    files: &[String],
) -> Result<std::collections::BTreeSet<String>, AxError> {
    let mut cues = Vec::new();
    for file in files {
        for name in symbol_names(pool, file).await? {
            cues.extend(automatic_cues(&name));
        }
    }
    cues.sort();
    cues.dedup();
    if cues.is_empty() {
        return Ok(std::collections::BTreeSet::new());
    }
    let json = serde_json::to_string(&cues).unwrap_or_else(|_| "[]".into());
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT memory_id FROM memory_cues WHERE cue IN (SELECT value FROM json_each(?))",
    )
    .bind(json)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err_pub(pool, e))?;
    Ok(ids.into_iter().collect())
}

pub fn files_overlap(open: &[String], memory_files: &[String]) -> bool {
    open.iter().any(|file| {
        memory_files
            .iter()
            .any(|stored| stored == file || stored.ends_with(file) || file.ends_with(stored))
    })
}

#[cfg(test)]
mod episode_id_tests {
    use super::*;

    async fn open_db(dir: &std::path::Path) -> ax_db::Database {
        ax_db::Database::open(&dir.join("ax.db")).await.unwrap()
    }

    #[tokio::test]
    async fn earlier_episode_count_searches_the_primary_key() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_db(dir.path()).await;
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "EXPLAIN QUERY PLAN {EARLIER_EPISODES_SQL}"
        )))
        .bind("graph-0123456789abcdef")
        .bind("graph-0123456789abcdef-")
        .bind("graph-0123456789abcdef.")
        .fetch_all(db.pool())
        .await
        .unwrap();
        let detail = plan
            .iter()
            .map(|row| row.3.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            detail.contains("SEARCH") && !detail.contains("SCAN"),
            "the count must use the primary key, not scan every memory: {detail}"
        );
    }

    /// Each graph episode replaces its cues by memory id; on a key of
    /// (cue, memory_id) that scanned every cue without its own index.
    #[tokio::test]
    async fn replacing_a_memorys_cues_searches_by_memory_id() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_db(dir.path()).await;
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(
            "EXPLAIN QUERY PLAN DELETE FROM memory_cues WHERE memory_id = ? AND source != 'trigger'",
        )
        .bind("graph-0123456789abcdef")
        .fetch_all(db.pool())
        .await
        .unwrap();
        let detail = plan
            .iter()
            .map(|row| row.3.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            detail.contains("idx_memory_cues_memory"),
            "uses the memory_id index: {detail}"
        );
    }

    #[tokio::test]
    async fn a_repeated_episode_gets_the_next_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_db(dir.path()).await;
        ensure_vec_table(db.pool()).await.unwrap();
        let mut conn = db.pool().acquire().await.unwrap();
        for _ in 0..3 {
            write_graph_episode(
                &mut conn, "sym-1", "changed", "save", "function", "src/a.rs", "fp",
            )
            .await
            .unwrap();
        }
        // Another base that shares the prefix must not be counted.
        write_graph_episode(
            &mut conn, "sym-10", "changed", "save", "function", "src/a.rs", "fp",
        )
        .await
        .unwrap();
        let base = format!("graph-{}", stable_id("sym-1|changed|fp"));
        let mut ids: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM memories WHERE kind = 'graph_diff' AND id >= ? AND id < ?",
        )
        .bind(&base)
        .bind(format!("{base}/"))
        .fetch_all(&mut *conn)
        .await
        .unwrap();
        ids.sort();
        assert_eq!(
            ids,
            vec![base.clone(), format!("{base}-2"), format!("{base}-3")]
        );
    }
}

//! What was done in a period: every registered turn (live hooks, CLI and MCP
//! turns, imported chats) with its request and answer, grouped by day and chat.
//! It answers "what did I do last week" without a search word.

use std::collections::BTreeMap;

use serde::Serialize;
use sqlx::SqlitePool;

/// One turn in an overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewTurn {
    pub at_ms: i64,
    pub turn: String,
    pub request: String,
    pub answer: Option<String>,
}

/// One chat in an overview, with its turns in the period.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewChat {
    pub project: String,
    pub session: String,
    pub title: Option<String>,
    pub agent: Option<String>,
    /// The folder the chat ran in, when it is not the project.
    pub source_dir: Option<String>,
    pub turns: Vec<OverviewTurn>,
}

/// A dated commit for an overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewCommit {
    pub at_ms: i64,
    pub hash: String,
    pub subject: String,
    /// The git folder the commit was read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// That folder's git remote (credentials dropped), so a commit links to its page on the forge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
}

/// Commits an overview lists per day (the latest ones).
const COMMITS_PER_DAY: usize = 25;
/// Characters of a request or an answer an overview shows.
const LINE_CHARS: usize = 160;

/// The contents of every `<tag ...>` element whose opening tag holds `attr`.
fn elements<'a>(text: &'a str, tag: &str, attr: Option<&str>) -> Vec<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start..];
        let Some(head_end) = after.find('>') else {
            break;
        };
        let head = &after[..head_end];
        let body = &after[head_end + 1..];
        let Some(end) = body.find(&close) else {
            break;
        };
        if attr.is_none_or(|a| head.contains(a)) {
            out.push(&body[..end]);
        }
        rest = &body[end + close.len()..];
    }
    out
}

/// A client's own text that starts a resumed chat or an automatic turn.
fn is_resume_text(text: &str) -> bool {
    text.starts_with("This session is being continued")
        || text.starts_with("[auto-continue]")
        || text.starts_with("[Request interrupted")
}

/// What a person asked, from a request a project or a coordinator wrapped:
/// the person's own cited messages, else the human message of a wake, else the
/// coordinator's note; a plain request as it is.
pub fn request_text(text: &str) -> String {
    let cited = elements(text, "cited", Some("author=\"user\""));
    let picked = if !cited.is_empty() {
        cited
    } else {
        let human = elements(text, "message", Some("from=\"human\""));
        if !human.is_empty() {
            human
        } else {
            elements(text, "note", None)
        }
    };
    if picked.is_empty() {
        return text.to_string();
    }
    picked.join("\n")
}

fn first_line(text: &str) -> String {
    let spoken = crate::envelope::unwrap(text).text;
    let line = spoken
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let mut out: String = line.chars().take(LINE_CHARS).collect();
    if line.chars().count() > LINE_CHARS {
        out.push('…');
    }
    out
}

/// A stored request as one line. A summary that is only the opening of an envelope
/// (older versions stored `<wake reason=…>` and nothing of what was said) is named
/// by its envelope, as new summaries are, so the turn and its chat stay listed.
fn request_line(summary: &str) -> String {
    let line = first_line(summary);
    if !line.is_empty() {
        return line;
    }
    match crate::envelope::unwrap(summary).kind {
        Some(kind) if kind != crate::envelope::EnvelopeKind::Continued => {
            format!("{} message", kind.label())
        }
        _ => line,
    }
}

type TurnRow = (
    String,
    String,
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Where a turn stands in a period: start (ms), project, session, turn id.
/// Turns are read in this order, so a key names the place a page stopped.
type TurnKey = (i64, String, String, String);

/// A page stop as text for `--cursor` / `cursor`.
fn encode_cursor(key: &TurnKey) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(serde_json::json!([key.0, key.1, key.2, key.3]).to_string())
}

fn decode_cursor(cursor: &str) -> Result<TurnKey, String> {
    use base64::Engine;
    let bad =
        || "cursor is not one ax history gave: pass nextCursor of the previous page".to_string();
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(cursor.trim())
        .map_err(|_| bad())?;
    serde_json::from_slice::<TurnKey>(&bytes).map_err(|_| bad())
}

/// One page of a period's chats.
#[derive(Debug, Clone, Default)]
pub struct ChatPage {
    pub chats: Vec<OverviewChat>,
    /// Set when the period holds earlier turns than this page: pass it as the
    /// cursor of the next call. `None` on the last page.
    pub next_cursor: Option<String>,
}

/// The chats with turns between `since_ms` and `until_ms`, oldest first, in one
/// project or (`None`) in every project and folder. At most `limit` turns: the
/// newest of a longer period (see [`chats_page`] for the earlier ones).
pub async fn chats_in_period(
    project: Option<&str>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
) -> Result<Vec<OverviewChat>, String> {
    Ok(chats_page(project, since_ms, until_ms, limit, None)
        .await?
        .chats)
}

/// A page of at most `limit` turns of the period: the newest ones, or with
/// `cursor` (the previous page's `next_cursor`) the ones before that page.
/// Within a page the chats and turns read oldest first. Pages follow each
/// other without a gap or a repeat, over one store or all of them: every turn
/// comes exactly once.
pub async fn chats_page(
    project: Option<&str>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
    cursor: Option<&str>,
) -> Result<ChatPage, String> {
    let pools = history_pools(project).await?;
    chats_page_over(&pools, project, since_ms, until_ms, limit, cursor).await
}

/// [`chats_page`] without the answers: the requests as the registry keeps
/// them. Reading every chat's own entries for its answers is most of what a
/// page costs (0.5 s of the 1.5 s a question about a month of 830 requests
/// took, recall lab 2026-12-23), and a digest of the period names no answer.
/// A chat the registry kept no readable line of a request of (the opening of
/// an envelope, a resumed summary) is still read, so the page holds the same
/// turns under the same words.
async fn chats_page_light(
    project: Option<&str>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
) -> Result<ChatPage, String> {
    let pools = history_pools(project).await?;
    chats_page_over_with(&pools, project, since_ms, until_ms, limit, None, false).await
}

/// [`chats_page`] over the given stores.
async fn chats_page_over(
    pools: &[SqlitePool],
    project: Option<&str>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
    cursor: Option<&str>,
) -> Result<ChatPage, String> {
    chats_page_over_with(pools, project, since_ms, until_ms, limit, cursor, true).await
}

/// [`chats_page_over`]; without `answers` see [`chats_page_light`].
async fn chats_page_over_with(
    pools: &[SqlitePool],
    project: Option<&str>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
    cursor: Option<&str>,
    answers: bool,
) -> Result<ChatPage, String> {
    let limit = limit.max(1);
    let after = cursor.map(decode_cursor).transpose()?;
    // The page's turns by key, over every store: the newest `limit` before the cursor.
    let mut keys: Vec<TurnKey> = Vec::new();
    for pool in pools {
        keys.extend(turn_keys(pool, project, since_ms, until_ms, limit + 1, after.as_ref()).await?);
    }
    keys.sort_by(|a, b| b.cmp(a));
    keys.dedup();
    let more = keys.len() > limit;
    keys.truncate(limit);
    let last = keys.last().cloned();
    let mut chats = Vec::new();
    if last.is_some() {
        for pool in pools {
            chats.extend(
                chats_between_keys(
                    pool,
                    project,
                    since_ms,
                    until_ms,
                    limit,
                    after.as_ref(),
                    last.as_ref(),
                    answers,
                )
                .await?,
            );
        }
    }
    chats.sort_by_key(|c: &OverviewChat| c.turns.first().map_or(0, |t| t.at_ms));
    Ok(ChatPage {
        chats,
        next_cursor: last.filter(|_| more).map(|k| encode_cursor(&k)),
    })
}

/// The keys of the newest `limit` turns of the period before `after`, newest first.
async fn turn_keys(
    pool: &SqlitePool,
    project: Option<&str>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
    after: Option<&TurnKey>,
) -> Result<Vec<TurnKey>, String> {
    sqlx::query_as(
        "SELECT t.started_at_ms, t.project_id, t.session_id, t.turn_id
         FROM ax_session_turn t
         WHERE (?1 IS NULL OR t.project_id = ?1) AND t.started_at_ms BETWEEN ?2 AND ?3
           AND t.origin != 'agent'
           AND (?5 IS NULL OR (t.started_at_ms, t.project_id, t.session_id, t.turn_id)
                < (?5, ?6, ?7, ?8))
         ORDER BY t.started_at_ms DESC, t.project_id DESC, t.session_id DESC, t.turn_id DESC
         LIMIT ?4",
    )
    .bind(project)
    .bind(since_ms)
    .bind(until_ms)
    .bind(limit.max(1) as i64)
    .bind(after.map(|k| k.0))
    .bind(after.map(|k| k.1.as_str()))
    .bind(after.map(|k| k.2.as_str()))
    .bind(after.map(|k| k.3.as_str()))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

/// The stores to read for `project`: its own (or the home store when it is
/// not an ax project), or for `None` every store this machine knows.
async fn history_pools(project: Option<&str>) -> Result<Vec<SqlitePool>, String> {
    match project {
        Some(project) => Ok(vec![crate::project_store::open_project_pool(Path::new(
            project,
        ))
        .await
        .map_err(|e| e.to_string())?]),
        None => Ok(crate::project_store::all_history_pools()
            .await
            .into_iter()
            .map(|(_, pool)| pool)
            .collect()),
    }
}

/// The folders recorded chats ran in between `since_ms` and `until_ms` (project and
/// source folders), the places History lists commits from.
pub async fn chat_folders(since_ms: i64, until_ms: i64) -> Vec<String> {
    let chats = chats_in_period(None, since_ms, until_ms, 5_000)
        .await
        .unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for chat in chats {
        for dir in [Some(chat.project), chat.source_dir].into_iter().flatten() {
            if !out.contains(&dir) {
                out.push(dir);
            }
        }
    }
    out
}

/// The person's requests per chat between `since_ms` and `until_ms`. Turns
/// marked `origin = agent` (subagent prompts a hook recorded, found by the
/// chat import) are not requests and are left out.
#[cfg(test)]
pub(crate) async fn chats_in_period_with(
    pool: &SqlitePool,
    project: Option<&str>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
) -> Result<Vec<OverviewChat>, String> {
    chats_between_keys(pool, project, since_ms, until_ms, limit, None, None, true).await
}

/// As [`chats_in_period_with`], for the turns before `after` back to and with `last`
/// (without both: the period's oldest `limit` turns). Without `answers` a
/// chat's own entries are read only where the registry kept no readable line
/// of a request ([`chats_page_light`]).
#[allow(clippy::too_many_arguments)]
async fn chats_between_keys(
    pool: &SqlitePool,
    project: Option<&str>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
    after: Option<&TurnKey>,
    last: Option<&TurnKey>,
    answers: bool,
) -> Result<Vec<OverviewChat>, String> {
    let rows: Vec<TurnRow> = sqlx::query_as(
        "SELECT t.project_id, t.session_id, t.turn_id, t.prompt_summary, t.started_at_ms,
                t.source_dir, s.title, s.agent
         FROM ax_session_turn t
         LEFT JOIN ax_session s ON s.project_id = t.project_id AND s.session_id = t.session_id
         WHERE (?1 IS NULL OR t.project_id = ?1) AND t.started_at_ms BETWEEN ?2 AND ?3
           AND t.origin != 'agent'
           AND (?5 IS NULL OR (t.started_at_ms, t.project_id, t.session_id, t.turn_id)
                < (?5, ?6, ?7, ?8))
           AND (?9 IS NULL OR (t.started_at_ms, t.project_id, t.session_id, t.turn_id)
                >= (?9, ?10, ?11, ?12))
         ORDER BY t.started_at_ms, t.project_id, t.session_id, t.turn_id LIMIT ?4",
    )
    .bind(project)
    .bind(since_ms)
    .bind(until_ms)
    .bind(limit.max(1) as i64)
    .bind(after.map(|k| k.0))
    .bind(after.map(|k| k.1.as_str()))
    .bind(after.map(|k| k.2.as_str()))
    .bind(after.map(|k| k.3.as_str()))
    .bind(last.map(|k| k.0))
    .bind(last.map(|k| k.1.as_str()))
    .bind(last.map(|k| k.2.as_str()))
    .bind(last.map(|k| k.3.as_str()))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut chats: Vec<OverviewChat> = Vec::new();
    // Per chat: the registry kept no readable line of one of its requests.
    let mut unread: Vec<bool> = Vec::new();
    let mut index: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (project, session, turn, summary, at_ms, source_dir, title, agent) in rows {
        let key = (project.clone(), session.clone());
        let at = *index.entry(key).or_insert_with(|| {
            chats.push(OverviewChat {
                project,
                session,
                title: title.map(|t| first_line(&t)).filter(|t| !t.is_empty()),
                agent,
                source_dir: None,
                turns: Vec::new(),
            });
            unread.push(false);
            chats.len() - 1
        });
        let chat = &mut chats[at];
        if chat.source_dir.is_none() {
            chat.source_dir = source_dir;
        }
        let request = request_line(&summary);
        // Nothing of what was asked: the opening of an envelope, or the
        // summary a resumed chat repeats. Its chat says what was asked.
        if first_line(&summary).is_empty() || is_resume_text(&request) {
            unread[at] = true;
        }
        chat.turns.push(OverviewTurn {
            at_ms,
            turn,
            request,
            answer: None,
        });
    }
    for (chat, unread) in chats.iter_mut().zip(unread) {
        if answers || unread {
            fill_from_conversation(pool, chat, until_ms).await;
        }
        // A resumed chat repeats a summary as its request: that is no request.
        for turn in &mut chat.turns {
            if is_resume_text(&turn.request) {
                turn.request.clear();
            }
        }
        chat.turns
            .retain(|t| !t.request.is_empty() || t.answer.is_some());
        // A title that is a client wrapper or a resumed summary names nothing.
        let weak = chat
            .title
            .as_deref()
            .is_none_or(|t| t.starts_with('<') || is_resume_text(t));
        if weak {
            chat.title = chat
                .turns
                .iter()
                .map(|t| t.request.clone())
                .find(|r| !r.is_empty());
        }
    }
    chats.retain(|c| !c.turns.is_empty());
    Ok(chats)
}

/// Requests the registry kept only as a wrapper, and every answer, from the
/// chat's conversation: the entries between a turn's start and the next one's.
async fn fill_from_conversation(pool: &SqlitePool, chat: &mut OverviewChat, until_ms: i64) {
    let Some(first) = chat.turns.first().map(|t| t.at_ms) else {
        return;
    };
    let entries: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT e.kind, e.body, e.created_at FROM ax_durable_entry e
         JOIN ax_durable_scope s ON s.conversation = e.conversation_id
         WHERE s.project = ? AND s.session = ? AND e.kind IN ('user', 'assistant')
           AND e.created_at >= ? AND e.created_at <= ?
         ORDER BY e.id",
    )
    .bind(&chat.project)
    .bind(&chat.session)
    .bind(first.div_euclid(1000))
    // An answer can come well after the period's last request.
    .bind(until_ms.div_euclid(1000) + 6 * 3600)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let starts: Vec<i64> = chat
        .turns
        .iter()
        .map(|t| t.at_ms.div_euclid(1000))
        .collect();
    for (i, turn) in chat.turns.iter_mut().enumerate() {
        let from = starts[i];
        let to = starts.get(i + 1).copied().unwrap_or(i64::MAX);
        let mine = entries
            .iter()
            .filter(|(_, _, at)| *at >= from && *at < to.max(from + 1));
        let mut answer = None;
        let mut request_seen = false;
        for (kind, body, _) in mine {
            if kind == "user" && !request_seen {
                // The whole request beats the registry's clipped summary.
                let line = first_line(body);
                if !line.is_empty() {
                    turn.request = line;
                }
                request_seen = true;
            } else if kind == "assistant" {
                let line = first_line(body);
                if !line.is_empty() {
                    answer = Some(line);
                }
            }
        }
        turn.answer = answer;
    }
}

/// A merged pull request repeats its branch commit with ` (#123)`: one line.
fn commit_key(subject: &str) -> String {
    let trimmed = subject.trim();
    match trimmed.rfind(" (#") {
        Some(at) if trimmed.ends_with(')') => trimmed[..at].to_string(),
        _ => trimmed.to_string(),
    }
}

/// The key two copies of one commit share (a merged PR repeats its branch commit).
pub(crate) fn commit_subject_key(subject: &str) -> String {
    commit_key(subject)
}

/// `ms` in local time, formatted.
pub fn local_time(ms: i64, format: &str) -> String {
    local(ms, format)
}

/// Commits in `root` between the two moments, oldest first. Empty outside git.
pub fn commits_in_period(
    root: &std::path::Path,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
) -> Vec<OverviewCommit> {
    let log = |merges: bool| -> Option<String> {
        let mut cmd = std::process::Command::new("git");
        cmd.current_dir(root).args([
            "log",
            "--all",
            "-n",
            &limit.max(1).to_string(),
            "--format=%h%x09%ct%x09%s",
            &format!("--since=@{}", since_ms.div_euclid(1000)),
            &format!("--until=@{}", until_ms.div_euclid(1000)),
        ]);
        if merges {
            cmd.arg("--merges");
        }
        let output = cmd.output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let Some(mut text) = log(false) else {
        return Vec::new();
    };
    // A busy day has more commits than `limit`, and the newest win. Merges are the
    // pull requests of the day: "which PRs were merged yesterday" must see every one.
    if text.lines().count() >= limit.max(1) {
        if let Some(merges) = log(true) {
            text.push('\n');
            text.push_str(&merges);
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut hashes = std::collections::BTreeSet::new();
    let remote = ax_memory::commit_show::repo_remote(root);
    let mut commits: Vec<OverviewCommit> = text
        .lines()
        .filter(|line| hashes.insert(line.split('\t').next().unwrap_or("").to_string()))
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (hash, secs, subject) = (parts.next()?, parts.next()?, parts.next()?);
            // A cherry-pick is the same work: one subject at one time is one line.
            let at_ms = secs.parse::<i64>().ok()? * 1000;
            seen.insert(commit_key(subject)).then(|| OverviewCommit {
                at_ms,
                hash: hash.to_string(),
                subject: subject.to_string(),
                folder: Some(root.display().to_string()),
                remote: remote.clone(),
            })
        })
        .collect();
    commits.sort_by_key(|c| c.at_ms);
    commits
}

/// When the history starts: the first recorded turn in any project, or the first commit
/// of `root`, whichever is older. None when there is neither. History sizes its one
/// scrollbar over "all time" from it, instead of from a fixed year.
pub async fn first_activity_ms(root: &std::path::Path) -> Option<i64> {
    let turn: Option<i64> = match crate::store::open_pool().await {
        Ok(pool) => sqlx::query_scalar("SELECT MIN(started_at_ms) FROM ax_session_turn")
            .fetch_one(&pool)
            .await
            .ok()
            .flatten(),
        Err(_) => None,
    };
    let root = root.to_path_buf();
    let commit = tokio::task::spawn_blocking(move || first_commit_ms(&root))
        .await
        .ok()
        .flatten();
    match (turn, commit) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The commit time of the oldest root commit in `root`, or None outside git.
fn first_commit_ms(root: &std::path::Path) -> Option<i64> {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args(["log", "--all", "--max-parents=0", "--format=%ct"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|l| l.trim().parse::<i64>().ok())
        .min()
        .map(|secs| secs * 1000)
}

fn local(ms: i64, format: &str) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format(format).to_string())
        .unwrap_or_default()
}

fn home_short(path: &str) -> String {
    match ax_utils::paths::home_dir() {
        Some(home) => {
            let home = home.to_string_lossy().into_owned();
            path.strip_prefix(&home)
                .map_or_else(|| path.to_string(), |rest| format!("~{rest}"))
        }
        None => path.to_string(),
    }
}

/// A listing per day: the chats with their requests and answers, then the commits.
pub fn format_overview(
    chats: &[OverviewChat],
    commits: &[OverviewCommit],
    since_ms: i64,
    until_ms: i64,
    all_projects: bool,
) -> String {
    let period = format!(
        "{} – {}",
        local(since_ms, "%Y-%m-%d"),
        local(until_ms, "%Y-%m-%d")
    );
    if chats.is_empty() && commits.is_empty() {
        return format!("No chats or commits from {period}.");
    }
    // Day → chats (with only that day's turns) and commits.
    let mut days: BTreeMap<String, (Vec<OverviewChat>, Vec<&OverviewCommit>)> = BTreeMap::new();
    for chat in chats {
        let mut by_day: BTreeMap<String, Vec<OverviewTurn>> = BTreeMap::new();
        for turn in &chat.turns {
            by_day
                .entry(local(turn.at_ms, "%Y-%m-%d %a"))
                .or_default()
                .push(turn.clone());
        }
        for (day, turns) in by_day {
            let mut part = chat.clone();
            part.turns = turns;
            days.entry(day).or_default().0.push(part);
        }
    }
    for commit in commits {
        days.entry(local(commit.at_ms, "%Y-%m-%d %a"))
            .or_default()
            .1
            .push(commit);
    }
    let turns: usize = chats.iter().map(|c| c.turns.len()).sum();
    let mut out = format!(
        "Work from {period}: {turns} request(s) in {} chat(s), {} commit(s).\n",
        chats.len(),
        commits.len()
    );
    for (day, (chats, commits)) in days {
        let count: usize = chats.iter().map(|c| c.turns.len()).sum();
        out.push_str(&format!(
            "\n## {day}: {count} request(s) in {} chat(s), {} commit(s)\n",
            chats.len(),
            commits.len()
        ));
        for chat in &chats {
            let title = chat.title.clone().unwrap_or_else(|| chat.session.clone());
            let mut place = Vec::new();
            if let Some(agent) = &chat.agent {
                place.push(agent.clone());
            }
            if all_projects {
                place.push(home_short(&chat.project));
            }
            if let Some(dir) = &chat.source_dir {
                place.push(format!("in {}", home_short(dir)));
            }
            let from = chat.turns.first().map_or(0, |t| t.at_ms);
            let to = chat.turns.last().map_or(0, |t| t.at_ms);
            out.push_str(&format!(
                "- Chat \"{title}\" {}–{}{} (session {})\n",
                local(from, "%H:%M"),
                local(to, "%H:%M"),
                if place.is_empty() {
                    String::new()
                } else {
                    format!(", {}", place.join(", "))
                },
                chat.session
            ));
            for turn in &chat.turns {
                let request = if turn.request.is_empty() {
                    "(continued)"
                } else {
                    turn.request.as_str()
                };
                out.push_str(&format!("  - {} {request}\n", local(turn.at_ms, "%H:%M")));
                if let Some(answer) = &turn.answer {
                    out.push_str(&format!("    → {answer}\n"));
                }
            }
        }
        if !commits.is_empty() {
            out.push_str("- Commits:\n");
            if commits.len() > COMMITS_PER_DAY {
                out.push_str(&format!(
                    "  - (+{} earlier; ax history --json lists all)\n",
                    commits.len() - COMMITS_PER_DAY
                ));
            }
            let skip = commits.len().saturating_sub(COMMITS_PER_DAY);
            for commit in commits.iter().skip(skip) {
                out.push_str(&format!(
                    "  - {} {} {}\n",
                    local(commit.at_ms, "%H:%M"),
                    commit.hash,
                    commit.subject
                ));
            }
        }
    }
    out.push_str(
        "\nA chat's whole exchange: ax durable read --session <session>. Words in a period: ax history <words> --since … --until …\n",
    );
    out
}

/// Characters of a chat's label in a digest.
const DIGEST_LABEL_CHARS: usize = 90;
/// Room a day (week, month) needs in a digest before days are grouped by week.
const DIGEST_BUCKET_CHARS: usize = 150;
/// The fewest characters of a chat's label a digest shows.
const DIGEST_LABEL_MIN: usize = 30;

fn clip_chars(text: &str, max: usize) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let mut out: String = one.chars().take(max).collect();
    out.push('…');
    out
}

/// A period's work in about `budget` characters: per day what was asked most
/// and in which chats, so a whole month fits where [`format_overview`] lists a
/// day or two. A long period is grouped by week, a longer one by month, and
/// each week or month says which of its days had work, so every day with
/// work is named however long the period is. Nothing is dropped without a
/// count of what was left out.
pub fn format_digest(
    chats: &[OverviewChat],
    commits: &[OverviewCommit],
    merged: &[MergedBranch],
    since_ms: i64,
    until_ms: i64,
    budget: usize,
) -> String {
    let period = format!(
        "{} – {}",
        local(since_ms, "%Y-%m-%d"),
        local(until_ms, "%Y-%m-%d")
    );
    if chats.is_empty() && commits.is_empty() {
        return format!("No chats or commits from {period}.");
    }
    let days: std::collections::BTreeSet<String> = chats
        .iter()
        .flat_map(|c| c.turns.iter().map(|t| local(t.at_ms, "%Y-%m-%d")))
        .chain(commits.iter().map(|c| local(c.at_ms, "%Y-%m-%d")))
        .collect();
    let turns: usize = chats.iter().map(|c| c.turns.len()).sum();
    let mut out = format!(
        "Work from {period}: {turns} request(s) in {} chat(s) on {} day(s), {} commit(s). In short; the chats that asked most come first.\n",
        chats.len(),
        days.len(),
        commits.len()
    );
    // The branches merged in the period, the one that brought in most first.
    if !merged.is_empty() {
        let mut line = String::from("Merged: ");
        let mut shown = 0;
        for branch in merged {
            let name = clip_chars(&branch.name, 48);
            if line.chars().count() + name.chars().count() + 2 > 360 {
                break;
            }
            if shown > 0 {
                line.push_str("; ");
            }
            line.push_str(&name);
            shown += 1;
        }
        if shown > 0 {
            if merged.len() > shown {
                line.push_str(&format!(" (+{} more)", merged.len() - shown));
            }
            out.push_str(&line);
            out.push('\n');
        }
    }
    const FOOT: &str = "A day in full: ax_history since=<YYYY-MM-DD> until=<YYYY-MM-DD>. A chat: ax_history fromSession=<session>.\n";
    let room = budget.saturating_sub(out.chars().count() + FOOT.chars().count());
    // By day; a period with more days than fit by week, then by month.
    let weeks: std::collections::BTreeSet<String> = days
        .iter()
        .filter_map(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .map(week_key)
        .collect();
    let by = if days.len() * DIGEST_BUCKET_CHARS <= room {
        0
    } else if weeks.len() * DIGEST_BUCKET_CHARS <= room {
        1
    } else {
        2
    };
    let key = |ms: i64| -> String {
        match by {
            0 => local(ms, "%Y-%m-%d %a"),
            1 => chrono::NaiveDate::parse_from_str(&local(ms, "%Y-%m-%d"), "%Y-%m-%d")
                .map(week_key)
                .unwrap_or_default(),
            _ => local(ms, "%Y-%m"),
        }
    };
    // Bucket → (chat index → its turns there, commits there, days there).
    type Bucket<'a> = (
        BTreeMap<usize, Vec<&'a OverviewTurn>>,
        Vec<&'a OverviewCommit>,
        std::collections::BTreeSet<String>,
    );
    let mut buckets: BTreeMap<String, Bucket> = BTreeMap::new();
    for (i, chat) in chats.iter().enumerate() {
        for turn in &chat.turns {
            let bucket = buckets.entry(key(turn.at_ms)).or_default();
            bucket.0.entry(i).or_default().push(turn);
            bucket.2.insert(local(turn.at_ms, "%Y-%m-%d"));
        }
    }
    for commit in commits {
        let bucket = buckets.entry(key(commit.at_ms)).or_default();
        bucket.1.push(commit);
        bucket.2.insert(local(commit.at_ms, "%Y-%m-%d"));
    }
    let share = room / buckets.len().max(1);
    for (name, (per_chat, commits, days)) in &buckets {
        let asked: usize = per_chat.values().map(Vec::len).sum();
        let mut part = match by {
            0 => format!(
                "\n## {name}: {asked} request(s) in {} chat(s), {} commit(s)\n",
                per_chat.len(),
                commits.len()
            ),
            _ => format!(
                "\n## {name}: {asked} request(s) in {} chat(s) on {} day(s), {} commit(s)\n",
                per_chat.len(),
                days.len(),
                commits.len()
            ),
        };
        // A week or a month says which of its days had work: "a day in
        // full" needs the day (a year named 2 of its 61 days, recall lab).
        if by > 0 {
            part.push_str(&format!("Days with work: {}\n", day_list(days, by == 2)));
        }
        let mut order: Vec<(&usize, &Vec<&OverviewTurn>)> = per_chat.iter().collect();
        order.sort_by(|a, b| {
            b.1.len()
                .cmp(&a.1.len())
                .then(a.1[0].at_ms.cmp(&b.1[0].at_ms))
        });
        let mut listed = 0;
        let mut listed_turns = 0;
        for (i, turns) in &order {
            let chat = &chats[**i];
            let label = chat
                .title
                .clone()
                .filter(|t| !t.trim().is_empty())
                .or_else(|| {
                    turns
                        .iter()
                        .find(|t| !t.request.is_empty())
                        .map(|t| t.request.clone())
                })
                .unwrap_or_default();
            let lead = format!(
                "- {}×, chat {}{}: \"",
                turns.len(),
                chat.session,
                chat.agent
                    .as_deref()
                    .map(|a| format!(" ({a})"))
                    .unwrap_or_default(),
            );
            // The label takes what the day has left, within its bounds.
            let used = part.chars().count() + lead.chars().count() + 2;
            let fits = share.saturating_sub(used);
            // The first chat of a day always; the others while the day has room.
            if listed > 0 && fits < DIGEST_LABEL_MIN + 30 {
                break;
            }
            let line = format!(
                "{lead}{}\"\n",
                clip_chars(&label, fits.clamp(DIGEST_LABEL_MIN, DIGEST_LABEL_CHARS))
            );
            part.push_str(&line);
            listed += 1;
            listed_turns += turns.len();
        }
        if listed < order.len() {
            part.push_str(&format!(
                "- (+{} chat(s), {} request(s))\n",
                order.len() - listed,
                asked - listed_turns
            ));
        }
        if per_chat.is_empty() {
            // A day of commits alone: what was committed.
            for commit in commits.iter().rev().take(2) {
                part.push_str(&format!(
                    "- commit {} {}\n",
                    commit.hash,
                    clip_chars(&commit.subject, DIGEST_LABEL_CHARS)
                ));
            }
        }
        out.push_str(&part);
    }
    out.push('\n');
    out.push_str(FOOT);
    out
}

/// The days of one week or month (`YYYY-MM-DD`, in order) as their day
/// numbers: "16, 17, 19"; with `runs` days that follow each other as one
/// ("1–3, 5, 8–12"), for a month.
fn day_list(days: &std::collections::BTreeSet<String>, runs: bool) -> String {
    let numbers: Vec<u32> = days
        .iter()
        .filter_map(|d| d.rsplit('-').next()?.parse().ok())
        .collect();
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < numbers.len() {
        let mut j = i;
        while runs && j + 1 < numbers.len() && numbers[j + 1] == numbers[j] + 1 {
            j += 1;
        }
        parts.push(if j > i + 1 {
            format!("{}–{}", numbers[i], numbers[j])
        } else if j == i + 1 {
            format!("{}, {}", numbers[i], numbers[j])
        } else {
            numbers[i].to_string()
        });
        i = j + 1;
    }
    parts.join(", ")
}

/// "week of 2026-11-16": the Monday a day's week starts on.
fn week_key(day: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    let monday = day - chrono::Duration::days(day.weekday().num_days_from_monday() as i64);
    format!("week of {}", monday.format("%Y-%m-%d"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_registry::{record_turn_start_with, TurnStart};

    /// A period with more turns than a page: every page says more follow, and
    /// the pages together hold each turn exactly once, over two stores and
    /// with turns that started in the same millisecond.
    /// A chat whose stored requests are only envelope openings (rows an older
    /// version wrote) is still in the overview; a turn with no text at all is not.
    #[tokio::test]
    async fn a_chat_with_only_envelope_openings_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("u.db"))
            .await
            .unwrap();
        for (session, turn, at) in [
            ("old", "t1", 1_000),
            ("old", "t2", 2_000),
            ("mark", "t1", 3_000),
        ] {
            record_turn_start_with(
                &pool,
                "/p/ax",
                TurnStart {
                    session_id: session.into(),
                    turn_id: turn.into(),
                    prompt: String::new(),
                    started_at_ms: at,
                    source: "import".into(),
                    ..TurnStart::default()
                },
            )
            .await
            .unwrap();
        }
        for (turn, summary) in [
            (
                "t1",
                "<wake reason=\"mention\" current-time=\"2026-12-10T07:19:40Z\">",
            ),
            ("t2", "<relay from=\"coordinator\" session=\"[redacted]\">"),
        ] {
            sqlx::query("UPDATE ax_session_turn SET prompt_summary = ? WHERE session_id = 'old' AND turn_id = ?")
                .bind(summary)
                .bind(turn)
                .execute(&pool)
                .await
                .unwrap();
        }
        let page = chats_page_over(&[pool], None, 0, i64::MAX, 10, None)
            .await
            .unwrap();
        assert_eq!(page.chats.len(), 1, "{:?}", page.chats);
        let requests: Vec<&str> = page.chats[0]
            .turns
            .iter()
            .map(|t| t.request.as_str())
            .collect();
        assert_eq!(page.chats[0].session, "old");
        assert_eq!(requests, ["Wake message", "Coordinator message"]);
    }

    #[tokio::test]
    async fn pages_of_a_long_period_hold_every_turn_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut pools = Vec::new();
        let day = 1_796_936_400_000_i64;
        let mut want = std::collections::BTreeSet::new();
        for (store, project) in [("a.db", "/p/ax"), ("b.db", "/p/other")] {
            let pool = crate::store::open_pool_at(&dir.path().join(store))
                .await
                .unwrap();
            for n in 0..23 {
                let turn = format!("t{n:02}");
                record_turn_start_with(
                    &pool,
                    project,
                    TurnStart {
                        session_id: format!("s-{}", n % 3),
                        turn_id: turn.clone(),
                        prompt: format!("Request {n} of {project}"),
                        // Three turns share each millisecond.
                        started_at_ms: day + (n / 3) * 1_000,
                        source: "hook".into(),
                        ..TurnStart::default()
                    },
                )
                .await
                .unwrap();
                want.insert((project.to_string(), format!("s-{}", n % 3), turn));
            }
            pools.push(pool);
        }
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        let mut oldest_so_far = i64::MAX;
        loop {
            let page = chats_page_over(&pools, None, 0, i64::MAX, 10, cursor.as_deref())
                .await
                .unwrap();
            pages += 1;
            let turns: usize = page.chats.iter().map(|c| c.turns.len()).sum();
            // Newest page first: nothing on this page is newer than the page before.
            let times = page
                .chats
                .iter()
                .flat_map(|c| c.turns.iter().map(|t| t.at_ms));
            assert!(times.clone().max().unwrap() <= oldest_so_far);
            oldest_so_far = times.min().unwrap();
            if pages == 1 {
                assert_eq!(
                    page.chats
                        .iter()
                        .flat_map(|c| c.turns.iter().map(|t| t.at_ms))
                        .max(),
                    Some(day + 7_000),
                    "the first page holds the newest turn"
                );
            }
            for chat in &page.chats {
                for turn in &chat.turns {
                    seen.push((
                        chat.project.clone(),
                        chat.session.clone(),
                        turn.turn.clone(),
                    ));
                }
            }
            match page.next_cursor {
                Some(next) => {
                    assert_eq!(turns, 10, "a page with more to come is full");
                    cursor = Some(next);
                }
                None => break,
            }
            assert!(pages < 10, "paging does not end");
        }
        assert_eq!(pages, 5, "46 turns in pages of 10");
        assert_eq!(seen.len(), 46, "no turn twice");
        assert_eq!(
            seen.into_iter().collect::<std::collections::BTreeSet<_>>(),
            want
        );
        // A period that fits one page has no cursor; a made-up cursor is refused.
        let whole = chats_page_over(&pools, None, 0, i64::MAX, 46, None)
            .await
            .unwrap();
        assert!(whole.next_cursor.is_none());
        assert!(
            chats_page_over(&pools, None, 0, i64::MAX, 10, Some("nonsense"))
                .await
                .is_err()
        );
    }

    #[test]
    fn a_capped_day_keeps_every_merged_pull_request() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str], at: &str| {
            let ok = std::process::Command::new("git")
                .current_dir(root)
                .args(args)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@t")
                .env("GIT_AUTHOR_DATE", at)
                .env("GIT_COMMITTER_DATE", at)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"], "2026-12-12T08:00:00Z");
        git(
            &["commit", "-q", "--allow-empty", "-m", "start"],
            "2026-12-12T08:00:00Z",
        );
        git(&["checkout", "-q", "-b", "feature"], "2026-12-12T08:00:00Z");
        git(
            &["commit", "-q", "--allow-empty", "-m", "the feature"],
            "2026-12-12T09:00:00Z",
        );
        git(&["checkout", "-q", "main"], "2026-12-12T09:00:00Z");
        git(
            &[
                "merge",
                "-q",
                "--no-ff",
                "feature",
                "-m",
                "Merge pull request #558 from me/feature",
            ],
            "2026-12-12T09:30:00Z",
        );
        for hour in 10..14 {
            git(
                &[
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    &format!("later {hour}"),
                ],
                &format!("2026-12-12T{hour}:00:00Z"),
            );
        }
        let since = 1_797_033_600_000; // 2026-12-12T00:00:00Z
        let until = since + 86_400_000;
        let commits = commits_in_period(root, since, until, 3);
        let subjects: Vec<&str> = commits.iter().map(|c| c.subject.as_str()).collect();
        assert!(
            subjects.contains(&"Merge pull request #558 from me/feature"),
            "{subjects:?}"
        );
        assert!(subjects.contains(&"later 13"));
    }

    #[tokio::test]
    async fn a_period_lists_each_chat_with_requests_and_answers() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        let day = 1_796_936_400_000_i64;
        for (session, turn, prompt, at, folder) in [
            (
                "s-1",
                "t1",
                "Put the versions in the footer",
                day,
                Some("/w/forms"),
            ),
            (
                "s-1",
                "t2",
                "<system-reminder>x</system-reminder>",
                day + 60_000,
                None,
            ),
            ("s-2", "t1", "Other project work", day + 120_000, None),
        ] {
            let project = if session == "s-2" {
                "/p/other"
            } else {
                "/p/ax"
            };
            record_turn_start_with(
                &pool,
                project,
                TurnStart {
                    session_id: session.into(),
                    turn_id: turn.into(),
                    prompt: prompt.into(),
                    started_at_ms: at,
                    source: "hook".into(),
                    source_dir: folder.map(str::to_string),
                    ..TurnStart::default()
                },
            )
            .await
            .unwrap();
        }
        let conversation =
            crate::durable::project_conversation(&pool, std::path::Path::new("/p/ax"), "s-1")
                .await
                .unwrap();
        crate::durable::append_entry_at(
            &pool,
            &conversation,
            "assistant",
            "Both versions show.",
            day + 5_000,
        )
        .await
        .unwrap();
        crate::durable::append_entry_at(
            &pool,
            &conversation,
            "user",
            "Now the nav animation",
            day + 60_000,
        )
        .await
        .unwrap();
        let project = crate::context_cache::project_scope(std::path::Path::new("/p/ax"));
        let chats = chats_in_period_with(&pool, Some(&project), day - 1, day + 3_600_000, 100)
            .await
            .unwrap();
        assert_eq!(chats.len(), 1);
        let chat = &chats[0];
        assert_eq!(chat.source_dir.as_deref(), Some("/w/forms"));
        assert_eq!(chat.turns[0].answer.as_deref(), Some("Both versions show."));
        assert_eq!(chat.turns[1].request, "Now the nav animation");
        let all = chats_in_period_with(&pool, None, day - 1, day + 3_600_000, 100)
            .await
            .unwrap();
        assert_eq!(all.len(), 2);
        let text = format_overview(&chats, &[], day - 1, day + 3_600_000, false);
        assert!(text.contains("Put the versions in the footer"), "{text}");
        assert!(text.contains("→ Both versions show."), "{text}");
        assert!(text.contains("in /w/forms"), "{text}");
    }

    /// A digest reads the requests alone: the same turns as with the answers,
    /// a request the registry kept no line of still read from its chat.
    #[tokio::test]
    async fn a_page_without_answers_holds_the_same_turns() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("u.db"))
            .await
            .unwrap();
        let day = 1_796_936_400_000_i64;
        for (session, turn, prompt, at) in [
            ("s-1", "t1", "Sort the orders by date", day),
            ("s-1", "t2", "", day + 60_000),
            ("s-2", "t1", "Print the packing slip", day + 120_000),
        ] {
            record_turn_start_with(
                &pool,
                "/p/shop",
                TurnStart {
                    session_id: session.into(),
                    turn_id: turn.into(),
                    prompt: prompt.into(),
                    started_at_ms: at,
                    source: "hook".into(),
                    ..TurnStart::default()
                },
            )
            .await
            .unwrap();
        }
        let conversation =
            crate::durable::project_conversation(&pool, std::path::Path::new("/p/shop"), "s-1")
                .await
                .unwrap();
        for (kind, body, at) in [
            ("assistant", "The orders sort by date now.", day + 5_000),
            ("user", "And the returns too", day + 60_000),
            ("assistant", "The returns sort the same way.", day + 65_000),
        ] {
            crate::durable::append_entry_at(&pool, &conversation, kind, body, at)
                .await
                .unwrap();
        }
        let pools = [pool];
        let with = chats_page_over_with(&pools, None, day - 1, day + 86_400_000, 100, None, true)
            .await
            .unwrap()
            .chats;
        let without =
            chats_page_over_with(&pools, None, day - 1, day + 86_400_000, 100, None, false)
                .await
                .unwrap()
                .chats;
        let requests = |chats: &[OverviewChat]| -> Vec<(String, String)> {
            chats
                .iter()
                .flat_map(|c| {
                    c.turns
                        .iter()
                        .map(|t| (c.session.clone(), t.request.clone()))
                })
                .collect()
        };
        assert_eq!(requests(&with), requests(&without));
        assert_eq!(requests(&without).len(), 3);
        // The request with no line in the registry came from its chat.
        assert_eq!(without[0].turns[1].request, "And the returns too");
        // The chat that was not read has no answers; with them it has.
        assert!(without[1].turns[0].answer.is_none());
        assert_eq!(
            with[0].turns[0].answer.as_deref(),
            Some("The orders sort by date now.")
        );
    }

    #[test]
    fn the_days_of_a_week_or_a_month_are_said_short() {
        let days = |list: &[&str]| -> std::collections::BTreeSet<String> {
            list.iter().map(|d| d.to_string()).collect()
        };
        let week = days(&["2026-11-30", "2026-12-01", "2026-12-03"]);
        assert_eq!(day_list(&week, false), "30, 1, 3");
        let month = days(&[
            "2026-11-01",
            "2026-11-02",
            "2026-11-03",
            "2026-11-05",
            "2026-11-08",
            "2026-11-09",
            "2026-11-27",
        ]);
        assert_eq!(day_list(&month, true), "1–3, 5, 8, 9, 27");
        assert_eq!(day_list(&days(&[]), true), "");
    }
}

/// What a history question asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryPlan {
    /// Everything done in the period: no topic was named.
    Overview { since_ms: i64, until_ms: i64 },
    /// Turns, commits or chats about `query`, optionally in a period.
    Search {
        query: String,
        since_ms: Option<i64>,
        until_ms: Option<i64>,
    },
}

/// Read a history question. `since` and `until` take a date or a named period
/// ("last week", "gisteren"); a named `since` without `until` means that period.
/// A question that names a period ("what did I do last week") without a topic
/// asks for the overview of that period.
pub fn plan_history(
    query: Option<&str>,
    since: Option<&str>,
    until: Option<&str>,
    now_ms: i64,
) -> Result<HistoryPlan, String> {
    let bad = |flag: &str| {
        format!("{flag} takes a date (YYYY-MM-DD) or a period such as \"last week\", \"gisteren\", \"a month ago\", \"in oktober\" or \"last 3 days\"")
    };
    let mut since_ms = None;
    let mut until_ms = None;
    if let Some(text) = since.filter(|t| !t.trim().is_empty()) {
        let (start, end) = ax_memory::named_period(text, now_ms).ok_or_else(|| bad("since"))?;
        since_ms = Some(start);
        let is_date = ax_memory::parse_since(text).is_some();
        if !is_date && until.is_none() {
            until_ms = Some(end);
        }
    }
    if let Some(text) = until.filter(|t| !t.trim().is_empty()) {
        until_ms = Some(ax_memory::period_until(text, now_ms).ok_or_else(|| bad("until"))?);
    }
    let query = query.map(str::trim).unwrap_or("");
    if query.is_empty() {
        if since_ms.is_none() && until_ms.is_none() {
            return Err("give a query (file, symbol or topic) or a period: since / period (\"today\", \"last week\") or --since / --until".into());
        }
        return Ok(HistoryPlan::Overview {
            since_ms: since_ms.unwrap_or(0),
            until_ms: until_ms.unwrap_or(now_ms),
        });
    }
    if let Some(((start, end), rest)) = ax_memory::period_in_question(query, now_ms) {
        let since_ms = since_ms.unwrap_or(start);
        let until_ms = until_ms.unwrap_or(end);
        if ax_memory::is_period_only(&rest) || asks_for_the_period(&rest) {
            return Ok(HistoryPlan::Overview { since_ms, until_ms });
        }
        return Ok(HistoryPlan::Search {
            query: rest.trim().to_string(),
            since_ms: Some(since_ms),
            until_ms: Some(until_ms),
        });
    }
    // "welke bestanden zijn als laatste aangepast?": the recent days' own overview.
    if since_ms.is_none()
        && until_ms.is_none()
        && asks_for_recent(query)
        && asks_for_the_period(query)
    {
        return Ok(HistoryPlan::Overview {
            since_ms: now_ms - RECENT_DAYS * 24 * 60 * 60 * 1000,
            until_ms: now_ms,
        });
    }
    Ok(HistoryPlan::Search {
        query: query.to_string(),
        since_ms,
        until_ms,
    })
}

/// Days "recently" and "als laatste" look back.
const RECENT_DAYS: i64 = 7;

/// Words that ask about a period's work as a whole: what happened, which files
/// changed, activities grouped in a table. A question of only these (and
/// question words) names no topic.
const PERIOD_ASK_STEMS: &[&str] = &[
    "bestand",
    "file",
    "wijzig",
    "gewijzigd",
    "aangepast",
    "aanpas",
    "chang",
    "gebeur",
    "happen",
    "activiteit",
    "activit",
    "gegroepeerd",
    "group",
    "functionaliteit",
    "functional",
    "qua",
    "tabel",
    "table",
    "lijst",
    "list",
    "overzicht",
    "overview",
    "gedaan",
    "done",
    "laatst",
    "recent",
    "latest",
    "last",
    "commit",
    "chat",
    "oplever",
    "opgelever",
    "gelever",
    "deliver",
    "shipp",
    "merg",
    "gemerg",
    "feature",
    "verschillend",
    "history",
    "geschiedenis",
];

/// Words that ask what was delivered (merged, shipped) rather than everything done.
const DELIVERY_STEMS: &[&str] = &[
    "oplever",
    "opgelever",
    "gelever",
    "deliver",
    "shipp",
    "merg",
    "gemerg",
    "afgerond",
    "finished",
    "klaar",
];

/// Whether a question asks what was delivered in a period ("oplevering", "shipped").
pub fn asks_for_delivery(question: &str) -> bool {
    crate::topic_search::clean_topic(question)
        .words
        .iter()
        .any(|w| DELIVERY_STEMS.iter().any(|d| w.starts_with(d)))
}

/// One delivered feature: the merges that brought it in and its commits.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveredFeature {
    pub feature: String,
    /// (short hash, subject) of each merge.
    pub merges: Vec<(String, String)>,
    /// (short hash, subject) of each commit, merges left out.
    pub commits: Vec<(String, String)>,
    pub last_ms: i64,
}

/// A branch merged in a period and the commits of the period it brought in.
#[derive(Debug, Clone, PartialEq)]
pub struct MergedBranch {
    pub name: String,
    pub commits: usize,
    pub last_ms: i64,
}

/// The branches merged in the period on any branch of `root`, the one that
/// brought in the most commits first. A release, a deploy or a dependency
/// bump is no feature and is left out. Empty outside git.
///
/// One git call. What a merge brought in is counted in memory over the commits
/// of the period: asking git per merge took 10.7 s for a month with 231 merges
/// (recall lab, 2026-12-23), the one call took 0.1 s.
pub fn merged_in_period(
    root: &Path,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
) -> Vec<MergedBranch> {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args([
            "log",
            "--all",
            "-n",
            &limit.max(1).to_string(),
            "--format=%H%x1f%P%x1f%ct%x1f%s",
            &format!("--since=@{}", since_ms.div_euclid(1000)),
            &format!("--until=@{}", until_ms.div_euclid(1000)),
        ])
        .output();
    match output {
        Ok(o) if o.status.success() => merged_from_log(&String::from_utf8_lossy(&o.stdout)),
        _ => Vec::new(),
    }
}

/// [`merged_in_period`] over the lines of one `git log`: hash, parents,
/// commit time in seconds and subject, separated by the unit separator.
fn merged_from_log(log: &str) -> Vec<MergedBranch> {
    struct Row<'a> {
        parents: Vec<&'a str>,
        at_ms: i64,
        subject: &'a str,
    }
    let mut index: std::collections::HashMap<&str, usize> = Default::default();
    let mut rows: Vec<Row> = Vec::new();
    for line in log.lines() {
        let mut part = line.splitn(4, '\x1f');
        let (Some(hash), Some(parents), Some(at), Some(subject)) =
            (part.next(), part.next(), part.next(), part.next())
        else {
            continue;
        };
        let Ok(at) = at.trim().parse::<i64>() else {
            continue;
        };
        if index.contains_key(hash) {
            continue;
        }
        index.insert(hash, rows.len());
        rows.push(Row {
            parents: parents.split_whitespace().collect(),
            at_ms: at * 1000,
            subject,
        });
    }
    // A parent outside the period is not in the log: the walk stops there.
    let links: Vec<Vec<usize>> = rows
        .iter()
        .map(|r| {
            r.parents
                .iter()
                .filter_map(|p| index.get(p).copied())
                .collect()
        })
        .collect();
    // Which walk reached a commit last; no set is built per merge.
    let mut reached = vec![0u32; rows.len()];
    let mut walk = 0u32;
    let mut stack: Vec<usize> = Vec::new();
    // A commit belongs to the newest merge that brought it in, so a branch
    // that came in through another one is counted once. The log is newest first.
    let mut owned = vec![false; rows.len()];
    let mut merged: Vec<MergedBranch> = Vec::new();
    for row in rows.iter().filter(|r| r.parents.len() > 1) {
        let Some(name) = merged_feature(row.subject) else {
            continue;
        };
        // What the branch merged into already had.
        walk += 1;
        let had = walk;
        stack.extend(index.get(row.parents[0]).copied());
        while let Some(n) = stack.pop() {
            if reached[n] != had {
                reached[n] = had;
                stack.extend(links[n].iter().copied());
            }
        }
        // What the merged branch adds to that; a merge commit is no work of its own.
        walk += 1;
        let mut commits = 0;
        stack.extend(
            row.parents[1..]
                .iter()
                .filter_map(|p| index.get(p).copied()),
        );
        while let Some(n) = stack.pop() {
            if reached[n] != had && reached[n] != walk {
                reached[n] = walk;
                if !owned[n] {
                    owned[n] = true;
                    if rows[n].parents.len() < 2 {
                        commits += 1;
                    }
                }
                stack.extend(links[n].iter().copied());
            }
        }
        match merged
            .iter_mut()
            .find(|m| m.name.eq_ignore_ascii_case(&name))
        {
            Some(m) => {
                m.commits += commits;
                m.last_ms = m.last_ms.max(row.at_ms);
            }
            None => merged.push(MergedBranch {
                name,
                commits,
                last_ms: row.at_ms,
            }),
        }
    }
    // A release, a deploy or a dependency bump is no feature; taking main
    // into a branch is none either. They did own their commits above.
    merged.retain(|m| {
        let lower = m.name.to_lowercase();
        !["release/", "deploy/", "dependabot/", "revert-"]
            .iter()
            .any(|p| lower.starts_with(p))
            && !matches!(lower.as_str(), "main" | "master")
    });
    merged.sort_by_key(|m| (std::cmp::Reverse(m.commits), std::cmp::Reverse(m.last_ms)));
    merged
}

/// The feature a merge subject names: `Merge feature/x: …`, `Merge branch 'x'`,
/// `Merge pull request #1 from owner/x`.
fn merged_feature(subject: &str) -> Option<String> {
    let rest = subject.strip_prefix("Merge ")?;
    let rest = rest
        .strip_prefix("branch '")
        .or_else(|| rest.strip_prefix("remote-tracking branch '"))
        .unwrap_or(rest);
    let rest = match rest.strip_prefix("pull request #") {
        Some(pr) => pr
            .split_once(" from ")?
            .1
            .split_once('/')
            .map_or(pr, |(_, b)| b),
        None => rest,
    };
    let name: String = rest
        .chars()
        .take_while(|c| !matches!(c, ':' | '\'' | ' ' | '('))
        .collect();
    let name = name
        .trim_start_matches("origin/")
        .trim_start_matches("feature/")
        .trim_start_matches("feat/")
        .trim_start_matches("fix/")
        .to_string();
    (!name.is_empty() && name != "the").then_some(name)
}

/// The feature a plain commit belongs to by its own subject: `History chat: …` is "History chat".
fn subject_feature(subject: &str) -> Option<String> {
    let (head, _) = subject.split_once(": ")?;
    (head.split_whitespace().count() <= 4 && head.len() <= 40).then(|| head.trim().to_string())
}

/// What was delivered in the period on every branch of `root`, grouped by feature:
/// each merge's commits under the feature it names, other commits under the
/// feature their subject names, the rest under "Other changes". Newest first.
pub fn delivered_by_feature(root: &Path, since_ms: i64, until_ms: i64) -> Vec<DeliveredFeature> {
    let git = |args: &[String]| -> String {
        std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default()
    };
    let log = git(&[
        "log".into(),
        "--all".into(),
        format!("--since=@{}", since_ms.div_euclid(1000)),
        format!("--until=@{}", until_ms.div_euclid(1000)),
        "--format=%h%x1f%p%x1f%ct%x1f%s".into(),
    ]);
    struct Row {
        hash: String,
        parents: Vec<String>,
        at: i64,
        subject: String,
    }
    let rows: Vec<Row> = log
        .lines()
        .filter_map(|l| {
            let mut p = l.splitn(4, '\x1f');
            Some(Row {
                hash: p.next()?.to_string(),
                parents: p.next()?.split_whitespace().map(str::to_string).collect(),
                at: p.next()?.parse::<i64>().ok()? * 1000,
                subject: p.next()?.to_string(),
            })
        })
        .collect();
    let mut features: Vec<DeliveredFeature> = Vec::new();
    let mut owner: std::collections::HashMap<String, String> = Default::default();
    let add = |features: &mut Vec<DeliveredFeature>, name: &str, at: i64| -> usize {
        match features
            .iter()
            .position(|f| f.feature.eq_ignore_ascii_case(name))
        {
            Some(i) => {
                features[i].last_ms = features[i].last_ms.max(at);
                i
            }
            None => {
                features.push(DeliveredFeature {
                    feature: name.to_string(),
                    merges: Vec::new(),
                    commits: Vec::new(),
                    last_ms: at,
                });
                features.len() - 1
            }
        }
    };
    for row in rows.iter().filter(|r| r.parents.len() > 1) {
        let Some(name) = merged_feature(&row.subject) else {
            continue;
        };
        let i = add(&mut features, &name, row.at);
        features[i]
            .merges
            .push((row.hash.clone(), row.subject.clone()));
        let range = format!("{}..{}", row.parents[0], row.parents[1]);
        for hash in git(&[
            "rev-list".into(),
            "--abbrev-commit".into(),
            "--no-merges".into(),
            range,
        ])
        .lines()
        {
            owner
                .entry(hash.trim().to_string())
                .or_insert_with(|| name.clone());
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for row in rows.iter().filter(|r| r.parents.len() <= 1) {
        if !seen.insert(commit_key(&row.subject)) {
            continue;
        }
        let name = owner
            .iter()
            .find(|(h, _)| h.starts_with(&row.hash) || row.hash.starts_with(h.as_str()))
            .map(|(_, n)| n.clone())
            .or_else(|| subject_feature(&row.subject))
            .unwrap_or_else(|| "Other changes".to_string());
        let i = add(&mut features, &name, row.at);
        features[i]
            .commits
            .push((row.hash.clone(), row.subject.clone()));
    }
    features.sort_by_key(|f| std::cmp::Reverse(f.last_ms));
    features
}

/// Delivered features as text, one line each.
pub fn format_delivered(features: &[DeliveredFeature], since_ms: i64, until_ms: i64) -> String {
    let span = if local(since_ms, "%Y-%m-%d") == local(until_ms, "%Y-%m-%d") {
        local(since_ms, "%Y-%m-%d")
    } else {
        format!(
            "{} – {}",
            local(since_ms, "%Y-%m-%d"),
            local(until_ms, "%Y-%m-%d")
        )
    };
    if features.is_empty() {
        return format!("Nothing was merged or committed in {span}.");
    }
    let mut out = format!("Delivered in {span}, by feature:\n");
    for f in features {
        let mut what: Vec<String> = f
            .merges
            .iter()
            .map(|(_, s)| {
                s.split_once(": ")
                    .map_or(s.as_str(), |(_, d)| d)
                    .to_string()
            })
            .collect();
        if what.is_empty() {
            what = f.commits.iter().take(3).map(|(_, s)| s.clone()).collect();
        }
        let hashes: Vec<&str> = f
            .merges
            .iter()
            .chain(f.commits.iter())
            .take(4)
            .map(|(h, _)| h.as_str())
            .collect();
        out.push_str(&format!(
            "- {}: {} ({} merge(s), {} commit(s): {})\n",
            f.feature,
            what.join("; "),
            f.merges.len(),
            f.commits.len(),
            hashes.join(", ")
        ));
    }
    out
}

/// Whether `text` asks about the work of a period, not about a topic in it.
fn asks_for_the_period(text: &str) -> bool {
    crate::topic_search::clean_topic(text)
        .concepts
        .iter()
        .all(|c| {
            PERIOD_ASK_STEMS
                .iter()
                .any(|w| c.term.starts_with(w) || w.starts_with(c.term.as_str()))
        })
}

fn asks_for_recent(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "als laatste",
        "laatst",
        "recent",
        "latest",
        "last changed",
        "last modified",
        "most recent",
    ]
    .iter()
    .any(|w| lower.contains(w))
}

/// The overview of a period, ready to print: chats in `project` (or every
/// project), and the commits of the git folders those chats ran in.
pub async fn overview_text(
    project_root: Option<&std::path::Path>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
    json: bool,
) -> Result<String, String> {
    overview_page(project_root, since_ms, until_ms, limit, json, None).await
}

/// The line that ends a page when the period holds earlier requests than it shows.
pub fn more_line(shown: usize, cursor: &str) -> String {
    format!(
        "\nEarlier requests of this period are not on this page: it holds the newest {shown}. Earlier page: the same call with --cursor {cursor} (ax_history cursor).\n"
    )
}

/// The chats of a period (one page of at most `limit` turns) and the commits of
/// the git folders those chats ran in.
async fn load_overview(
    project_root: Option<&std::path::Path>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
    cursor: Option<&str>,
    commits_per_folder: usize,
) -> Result<(Vec<OverviewChat>, Vec<OverviewCommit>, Option<String>), String> {
    let project = project_root.map(crate::context_cache::project_scope);
    let page = chats_page(project.as_deref(), since_ms, until_ms, limit, cursor).await?;
    let next_cursor = page.next_cursor;
    let chats = page.chats;
    let commits = load_commits(project_root, &chats, since_ms, until_ms, commits_per_folder).await;
    Ok((chats, commits, next_cursor))
}

/// The commits of the period in the project's folder and in the folders the
/// chats ran in, oldest first, a commit two folders hold once. Each folder is
/// its own git call; they run side by side.
async fn load_commits(
    project_root: Option<&std::path::Path>,
    chats: &[OverviewChat],
    since_ms: i64,
    until_ms: i64,
    per_folder: usize,
) -> Vec<OverviewCommit> {
    let mut folders: Vec<std::path::PathBuf> =
        project_root.map(Path::to_path_buf).into_iter().collect();
    for chat in chats {
        for dir in [Some(&chat.project), chat.source_dir.as_ref()]
            .into_iter()
            .flatten()
        {
            let dir = std::path::PathBuf::from(dir);
            if !folders.contains(&dir) {
                folders.push(dir);
            }
        }
    }
    let reads: Vec<_> = folders
        .into_iter()
        .take(20)
        .map(|folder| {
            tokio::task::spawn_blocking(move || {
                commits_in_period(&folder, since_ms, until_ms, per_folder)
            })
        })
        .collect();
    let mut commits: Vec<OverviewCommit> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    // In the order of the folders: the project's own copy of a commit wins.
    for read in reads {
        for commit in read.await.unwrap_or_default() {
            if seen.insert(commit_key(&commit.subject)) {
                commits.push(commit);
            }
        }
    }
    commits.sort_by_key(|c| c.at_ms);
    commits
}

/// Characters a request takes in the listing at least ("  - 09:12 x" and the
/// line end), and a chat ("- Chat \"\" 09:12–09:40 (session )" and the line end).
const LISTED_TURN_CHARS: usize = 12;
const LISTED_CHAT_CHARS: usize = 30;
/// Turns a digest reads at most: a year of busy days.
const DIGEST_TURNS: usize = 20_000;
/// Commits a digest reads per folder at most.
const DIGEST_COMMITS: usize = 5_000;

/// The work of a period in at most `budget` characters: the listing of every
/// request when that fits, otherwise the digest ([`format_digest`]) of the
/// whole period. `None` as `project_root` is every project and folder. `own`
/// are the ids of the chat that asks: its requests are in its own context,
/// and a question about this week listed itself as work of today.
pub async fn overview_within(
    project_root: Option<&std::path::Path>,
    since_ms: i64,
    until_ms: i64,
    budget: usize,
    own: &[String],
) -> Result<String, String> {
    let project = project_root.map(crate::context_cache::project_scope);
    let others = |chats: Vec<OverviewChat>| -> Vec<OverviewChat> {
        chats
            .into_iter()
            .filter(|c| !own.iter().any(|id| same_chat_id(id, &c.session)))
            .collect()
    };
    let merged_of = |root: Option<&std::path::Path>| {
        let place = root.map(Path::to_path_buf);
        tokio::task::spawn_blocking(move || match place {
            Some(place) => merged_in_period(&place, since_ms, until_ms, DIGEST_COMMITS),
            None => Vec::new(),
        })
    };
    // The requests first, without their answers: when the listing cannot fit
    // whatever they say, the digest needs no answer and nothing more is read.
    let light = others(
        chats_page_light(project.as_deref(), since_ms, until_ms, DIGEST_TURNS)
            .await?
            .chats,
    );
    let turns: usize = light.iter().map(|c| c.turns.len()).sum();
    // The least the listing takes: a line per chat and per request, each with
    // its time. One in twenty off, as a few turns may be read differently
    // once their chat is.
    let least = (turns * LISTED_TURN_CHARS + light.len() * LISTED_CHAT_CHARS) * 19 / 20;
    if least > budget {
        // Every commit of the period, so each day has its own count; what
        // was merged is read beside it.
        let merged = merged_of(project_root);
        let commits = load_commits(project_root, &light, since_ms, until_ms, DIGEST_COMMITS).await;
        let merged = merged.await.unwrap_or_default();
        return Ok(format_digest(
            &light, &commits, &merged, since_ms, until_ms, budget,
        ));
    }
    let chats = others(
        chats_page(project.as_deref(), since_ms, until_ms, DIGEST_TURNS, None)
            .await?
            .chats,
    );
    let commits = load_commits(project_root, &chats, since_ms, until_ms, DIGEST_COMMITS).await;
    let full = format_overview(&chats, &commits, since_ms, until_ms, project_root.is_none());
    if full.chars().count() <= budget {
        return Ok(full);
    }
    let merged = merged_of(project_root).await.unwrap_or_default();
    Ok(format_digest(
        &chats, &commits, &merged, since_ms, until_ms, budget,
    ))
}

/// Whether two ids name one chat: the same id, or the same id behind the
/// prefix the registry gives an imported chat (`cur_<id>`, `vsc_<id>`).
fn same_chat_id(a: &str, b: &str) -> bool {
    fn bare(id: &str) -> &str {
        match id.split_once('_') {
            Some((prefix, rest))
                if rest.len() >= 8 && prefix.chars().all(|c| c.is_ascii_lowercase()) =>
            {
                rest
            }
            _ => id,
        }
    }
    !a.is_empty() && !b.is_empty() && (a == b || bare(a) == bare(b))
}

/// As [`overview_text`], one page: the newest turns, or those before `cursor`. A period with
/// more turns than `limit` says so: `more` and `nextCursor` in JSON, a closing
/// line in text. Nothing is left out without that mark.
pub async fn overview_page(
    project_root: Option<&std::path::Path>,
    since_ms: i64,
    until_ms: i64,
    limit: usize,
    json: bool,
    cursor: Option<&str>,
) -> Result<String, String> {
    let (chats, commits, next_cursor) =
        load_overview(project_root, since_ms, until_ms, limit, cursor, 200).await?;
    if json {
        return Ok(serde_json::json!({
            "sinceMs": since_ms,
            "untilMs": until_ms,
            "chats": chats,
            "commits": commits,
            "more": next_cursor.is_some(),
            "nextCursor": next_cursor,
        })
        .to_string());
    }
    let mut text = format_overview(&chats, &commits, since_ms, until_ms, project_root.is_none());
    if let Some(cursor) = &next_cursor {
        let shown: usize = chats.iter().map(|c| c.turns.len()).sum();
        text.push_str(&more_line(shown, cursor));
    }
    Ok(text)
}

use std::path::Path;

#[cfg(test)]
mod digest_tests {
    use super::*;

    const DAY: i64 = 24 * 3600 * 1000;
    // 2026-11-02 12:00 UTC, a Monday.
    const START: i64 = 1_793_620_800_000;

    fn chat(session: &str, title: &str, turns: &[(i64, &str)]) -> OverviewChat {
        OverviewChat {
            project: "/p/ax".into(),
            session: session.into(),
            title: (!title.is_empty()).then(|| title.to_string()),
            agent: Some("cursor".into()),
            source_dir: None,
            turns: turns
                .iter()
                .enumerate()
                .map(|(i, (at, request))| OverviewTurn {
                    at_ms: *at,
                    turn: format!("t{i}"),
                    request: (*request).to_string(),
                    answer: None,
                })
                .collect(),
        }
    }

    /// Twenty days of work, three chats a day: the listing is far over the
    /// budget, the digest names every day and the chat that asked most on it.
    #[test]
    fn a_month_fits_and_names_every_day() {
        let mut chats = Vec::new();
        for d in 0..20 {
            let at = START + d * DAY;
            let long: Vec<(i64, &str)> = (0..12)
                .map(|i| (at + i * 60_000, "bouw de export om"))
                .collect();
            chats.push(chat(
                &format!("busy-{d:02}"),
                &format!("Export day {d}"),
                &long,
            ));
            chats.push(chat(
                &format!("small-{d:02}-a"),
                "",
                &[(at + 1, "kleine vraag over de sidebar")],
            ));
            chats.push(chat(
                &format!("small-{d:02}-b"),
                "",
                &[(at + 2, "nog een kleine vraag")],
            ));
        }
        let commits = vec![OverviewCommit {
            at_ms: START + 25 * DAY,
            hash: "abc1234".into(),
            subject: "Fix the header of the month column".into(),
            folder: None,
            remote: None,
        }];
        let merged = [
            MergedBranch {
                name: "ledger".into(),
                commits: 9,
                last_ms: START + 6 * DAY,
            },
            MergedBranch {
                name: "export".into(),
                commits: 3,
                last_ms: START + 7 * DAY,
            },
        ];
        let until = START + 28 * DAY;
        let full = format_overview(&chats, &commits, START, until, false);
        assert!(full.chars().count() > 12_000, "{}", full.chars().count());
        let digest = format_digest(&chats, &commits, &merged, START, until, 4_000);
        assert!(
            digest.chars().count() <= 4_300,
            "{}",
            digest.chars().count()
        );
        assert!(
            digest.contains("280 request(s) in 60 chat(s) on 21 day(s), 1 commit(s)"),
            "{digest}"
        );
        // The merged branches in the order given: the one that brought in most first.
        assert!(digest.contains("Merged: ledger; export\n"), "{digest}");
        for d in 0..20 {
            let day = local(START + d * DAY, "%Y-%m-%d");
            assert!(
                digest.contains(&format!("## {day}")),
                "{day} missing:\n{digest}"
            );
            // The chat that asked most, with its id and what it is called.
            assert!(
                digest.contains(&format!(
                    "- 12×, chat busy-{d:02} (cursor): \"Export day {d}\""
                )),
                "{digest}"
            );
        }
        // What does not fit is counted, never dropped in silence.
        assert!(
            digest.contains("(+2 chat(s), 2 request(s))") || digest.contains("small-00-a"),
            "{digest}"
        );
        // A day of commits alone says what was committed.
        assert!(
            digest.contains("- commit abc1234 Fix the header of the month column"),
            "{digest}"
        );
        assert!(digest.contains("ax_history since=<YYYY-MM-DD>"), "{digest}");
    }

    /// What a merge brought in is counted from one log: the commits its
    /// branch adds to what the first parent had, a release left out.
    #[test]
    fn merged_branches_are_counted_from_one_log() {
        let line = |hash: &str, parents: &str, at: i64, subject: &str| {
            format!("{hash}\x1f{parents}\x1f{at}\x1f{subject}\n")
        };
        let mut log = String::new();
        // Newest first, as git gives it. Main: m0 - m1 - M1 - M2 - R.
        log += &line(
            "R",
            "M2 r1",
            90,
            "Merge pull request #4 from owner/release/2026.1.0",
        );
        log += &line("r1", "M2", 85, "Version 2026.1.0");
        log += &line(
            "M2",
            "M1 b3",
            80,
            "Merge pull request #3 from owner/feat/ledger",
        );
        log += &line("b3", "b2", 70, "Ledger: totals");
        log += &line("b2", "b1", 60, "Ledger: rows");
        // The ledger branch took main in once: that merge is no work of its own.
        log += &line("b1", "b0 m1", 55, "Merge branch 'main' into feat/ledger");
        log += &line("b0", "m0", 50, "Ledger: table");
        log += &line(
            "M1",
            "m1 a1",
            40,
            "Merge pull request #2 from owner/fix/export",
        );
        log += &line("a1", "m0", 30, "Export: header");
        log += &line("m1", "m0", 20, "Readme");
        // m0's own parent is older than the period: the walk stops there.
        log += &line("m0", "older", 10, "Start");
        let merged = merged_from_log(&log);
        let got: Vec<(&str, usize, i64)> = merged
            .iter()
            .map(|m| (m.name.as_str(), m.commits, m.last_ms))
            .collect();
        assert_eq!(got, vec![("ledger", 3, 80_000), ("export", 1, 40_000)]);
        assert!(merged_from_log("no log line\n").is_empty());

        // A branch that came in through another one: its commits belong to
        // the newest merge that brought them in, and are counted once.
        let mut log = String::new();
        log += &line(
            "M",
            "m0 p2",
            50,
            "Merge pull request #9 from owner/feat/parent",
        );
        log += &line(
            "p2",
            "p1 c1",
            40,
            "Merge branch 'feat/child' into feat/parent",
        );
        log += &line("c1", "m0", 30, "Child: one");
        log += &line("p1", "m0", 20, "Parent: one");
        log += &line("m0", "older", 10, "Start");
        let got: Vec<(String, usize)> = merged_from_log(&log)
            .into_iter()
            .map(|m| (m.name, m.commits))
            .collect();
        assert_eq!(
            got,
            vec![("parent".to_string(), 2), ("child".to_string(), 0)]
        );
    }

    /// A year of work is grouped by week or month, each with its counts.
    #[test]
    fn a_long_period_is_grouped() {
        let mut chats = Vec::new();
        for d in 0..200 {
            let at = START + d * DAY;
            chats.push(chat(&format!("c-{d:03}"), "", &[(at, "werk aan de admin")]));
        }
        let until = START + 200 * DAY;
        let digest = format_digest(&chats, &[], &[], START, until, 4_000);
        assert!(
            digest.chars().count() <= 4_400,
            "{}",
            digest.chars().count()
        );
        assert!(
            digest.contains("200 request(s) in 200 chat(s) on 200 day(s)"),
            "{digest}"
        );
        assert!(
            digest.contains("## week of 2026-11-02: 7 request(s) in 7 chat(s) on 7 day(s)")
                || digest.contains("## 2026-11: "),
            "{digest}"
        );
        // Each group says which of its days had work.
        let groups = digest.lines().filter(|l| l.starts_with("## ")).count();
        let day_lines: Vec<&str> = digest
            .lines()
            .filter(|l| l.starts_with("Days with work: "))
            .collect();
        assert_eq!(day_lines.len(), groups, "{digest}");
        assert!(
            day_lines.contains(&"Days with work: 2, 3, 4, 5, 6, 7, 8")
                || day_lines.contains(&"Days with work: 2–30"),
            "{digest}"
        );
        // Every request is counted in some group.
        let counted: usize = digest
            .lines()
            .filter(|l| l.starts_with("## "))
            .filter_map(|l| {
                l.split(": ")
                    .nth(1)?
                    .split(' ')
                    .next()?
                    .parse::<usize>()
                    .ok()
            })
            .sum();
        assert_eq!(counted, 200, "{digest}");
    }

    #[test]
    fn an_empty_period_says_so() {
        let text = format_digest(&[], &[], &[], START, START + DAY, 4_000);
        assert!(
            text.starts_with("No chats or commits from 2026-11-02"),
            "{text}"
        );
    }
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    #[test]
    fn a_period_without_a_topic_is_an_overview() {
        let now = 1_797_000_000_000;
        assert!(matches!(
            plan_history(Some("wat heb ik vorige week gedaan"), None, None, now),
            Ok(HistoryPlan::Overview { .. })
        ));
        assert!(matches!(
            plan_history(None, Some("gisteren"), None, now),
            Ok(HistoryPlan::Overview { .. })
        ));
        match plan_history(Some("footer yesterday"), None, None, now).unwrap() {
            HistoryPlan::Search {
                query, since_ms, ..
            } => {
                assert_eq!(query, "footer");
                assert!(since_ms.is_some());
            }
            other => panic!("{other:?}"),
        }
        assert!(plan_history(None, None, None, now).is_err());
        assert!(plan_history(None, Some("someday"), None, now).is_err());
    }
}

/// A chat entry that matches a topic.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatHit {
    pub at_ms: i64,
    pub project: String,
    pub session: String,
    pub kind: String,
    pub snippet: String,
    /// Share of the topic's words the entry holds (0..1).
    pub score: f64,
}

/// Most entries a topic search over chats reads.
const CHAT_SCAN: i64 = 50_000;
const MIN_TOPIC_CHARS: usize = 4;
/// Words that only frame a question; they say nothing about its topic.
const QUESTION_WORDS: &[&str] = &[
    "wanneer",
    "when",
    "what",
    "which",
    "where",
    "heb",
    "hebben",
    "have",
    "did",
    "does",
    "waar",
    "welke",
    "the",
    "and",
    "een",
    "het",
    "van",
    "voor",
    "with",
    "that",
    "this",
    "deze",
    "dat",
    "dit",
    "die",
    "ook",
    "also",
    "nog",
    "maar",
    "about",
    "over",
    "geplaatst",
    "gedaan",
    "gemaakt",
    "toegevoegd",
    "added",
    "made",
    "placed",
    "changed",
    "aangepast",
    "veranderd",
    "gewijzigd",
];

fn topic_words(query: &str) -> Vec<String> {
    let mut words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= MIN_TOPIC_CHARS && !QUESTION_WORDS.contains(&w.as_str()))
        .collect();
    words.sort();
    words.dedup();
    // A long prompt is searched by its most telling (longest) words.
    if words.len() > TOPIC_WORDS {
        words.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
        words.truncate(TOPIC_WORDS);
        words.sort();
    }
    words
}

/// Most words a topic search uses.
const TOPIC_WORDS: usize = 8;

/// Whether `text` (lower case) holds `word` or its stem: a Dutch compound such
/// as "versienummer" is found as "versie" too.
fn holds(text: &str, word: &str) -> bool {
    if text.contains(word) {
        return true;
    }
    let stem: String = word.chars().take(6).collect();
    stem.chars().count() >= 5 && stem != word && text.contains(&stem)
}

/// Chat requests and answers about `query`, best match first: entries holding
/// more of its words rank higher, then newer ones. Works across languages only
/// as far as words or stems are shared.
pub async fn chat_hits(
    project: Option<&str>,
    query: &str,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
    limit: usize,
) -> Result<Vec<ChatHit>, String> {
    let mut hits = Vec::new();
    for pool in history_pools(project).await? {
        hits.extend(chat_hits_with(&pool, project, query, since_ms, until_ms, limit).await?);
    }
    hits.sort_by(|a: &ChatHit, b: &ChatHit| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.kind.cmp(&b.kind).reverse())
            .then(b.at_ms.cmp(&a.at_ms))
    });
    hits.truncate(limit.max(1));
    Ok(hits)
}

pub(crate) async fn chat_hits_with(
    pool: &SqlitePool,
    project: Option<&str>,
    query: &str,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
    limit: usize,
) -> Result<Vec<ChatHit>, String> {
    let words = topic_words(query);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    // Each word, or the stem that finds its compounds, through the trigram index.
    let terms: Vec<String> = words
        .iter()
        .map(|w| {
            let stem: String = w.chars().take(6).collect();
            if stem.chars().count() >= 5 {
                stem
            } else {
                w.clone()
            }
        })
        .collect();
    let rows: Vec<(String, String, String, String, i64)> = sqlx::query_as(
        "SELECT s.project, s.session, e.kind, e.body, e.created_at
         FROM ax_durable_entry e
         JOIN ax_durable_scope s ON s.conversation = e.conversation_id
         WHERE (?1 IS NULL OR s.project = ?1) AND e.kind IN ('user', 'assistant')
           AND (?2 IS NULL OR e.created_at >= ?2) AND (?3 IS NULL OR e.created_at <= ?3)
           AND e.id IN (SELECT rowid FROM ax_durable_entry_fts WHERE ax_durable_entry_fts MATCH ?5)
         ORDER BY e.id DESC LIMIT ?4",
    )
    .bind(project)
    .bind(since_ms.map(|ms| ms.div_euclid(1000)))
    .bind(until_ms.map(|ms| ms.div_euclid(1000)))
    .bind(CHAT_SCAN)
    .bind(crate::durable::fts_any_of(&terms))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    // A one-word topic needs that word; a longer one at least half its words.
    let needed = words.len().div_ceil(2).max(1);
    let mut hits: Vec<ChatHit> = Vec::new();
    for (project, session, kind, body, at) in rows {
        let lower = body.to_lowercase();
        let found: Vec<&String> = words.iter().filter(|w| holds(&lower, w)).collect();
        if found.len() < needed {
            continue;
        }
        let at_byte = lower.find(found[0].as_str()).unwrap_or(0);
        let start = lower[..at_byte]
            .char_indices()
            .rev()
            .nth(60)
            .map_or(0, |(i, _)| i);
        let snippet: String = body[start.min(body.len())..]
            .chars()
            .take(220)
            .collect::<String>()
            .replace('\n', " ");
        hits.push(ChatHit {
            at_ms: at * 1000,
            project,
            session,
            kind,
            snippet,
            score: found.len() as f64 / words.len() as f64,
        });
    }
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.kind.cmp(&b.kind).reverse())
            .then(b.at_ms.cmp(&a.at_ms))
    });
    // One line per chat: its best hit. A chat that repeats a long brief in
    // every turn would fill the list otherwise.
    let mut seen = std::collections::BTreeSet::new();
    hits.retain(|h| seen.insert(h.session.clone()));
    hits.truncate(limit.max(1));
    Ok(hits)
}

/// Chat hits as lines under the turn and commit listing.
/// Counts the chats a search found as used, so their weight grows.
pub async fn record_found_chats(root: &Path, chats: &[ChatHit]) {
    let mut sessions: Vec<String> = chats.iter().map(|c| c.session.clone()).collect();
    sessions.dedup();
    crate::history_use::record_use(
        root,
        crate::history_use::UseKind::Conversation,
        &sessions,
        crate::history_use::UseVia::Search,
    )
    .await;
}

pub fn format_chat_hits(hits: &[ChatHit], all_projects: bool) -> String {
    if hits.is_empty() {
        return String::new();
    }
    let mut out = String::from("Chats:\n");
    for hit in hits {
        let place = if all_projects {
            format!(" [{}]", home_short(&hit.project))
        } else {
            String::new()
        };
        let who = if hit.kind == "user" {
            "asked"
        } else {
            "answered"
        };
        out.push_str(&format!(
            "{} {who} in chat {}{place}: {}\n",
            local(hit.at_ms, "%Y-%m-%d %H:%M"),
            hit.session,
            hit.snippet.trim()
        ));
    }
    out
}

#[cfg(test)]
mod topic_tests {
    use super::*;

    #[test]
    fn a_dutch_compound_finds_its_stem_and_question_words_are_ignored() {
        let words = topic_words("wanneer heb ik het versienummer van ax en ax admin geplaatst");
        assert_eq!(words, vec!["admin".to_string(), "versienummer".to_string()]);
        let text = "zet de versie van ax en ax admin in de footer";
        assert!(words.iter().all(|w| holds(text, w)));
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;

    #[test]
    fn a_chat_is_the_same_chat_behind_an_importers_prefix() {
        let id = "7d1f0c52-1a2b-4c3d-9e8f-0a1b2c3d4e5f";
        assert!(same_chat_id(id, id));
        assert!(same_chat_id(id, &format!("cur_{id}")));
        assert!(same_chat_id(&format!("curide_{id}"), &format!("vsc_{id}")));
        assert!(!same_chat_id(id, "8e2a1d63-1a2b-4c3d-9e8f-0a1b2c3d4e5f"));
        // An id with an underscore of its own is no prefixed id.
        assert!(!same_chat_id("axs_one", "one"));
        assert!(!same_chat_id("", ""));
    }

    #[test]
    fn a_wrapped_request_shows_what_the_person_wrote() {
        let relay = r#"<coordinator-relay><relay from="coordinator"><cited author="coordinator">Done.</cited><cited id="x" author="user" name="Gary">Put the versions in the footer</cited><note>Gary asks for versions.</note></relay></coordinator-relay>"#;
        assert_eq!(first_line(relay), "Put the versions in the footer");
        let wake = r#"<wake reason="mention"><project><thread><message trigger="true" from="human" author="Gary">Status</message></thread></project></wake>"#;
        assert_eq!(first_line(wake), "Status");
        let note = r#"<relay from="coordinator"><note>Build the history overview.</note></relay>"#;
        assert_eq!(first_line(note), "Build the history overview.");
        assert_eq!(first_line("plain ask"), "plain ask");
        assert_eq!(commit_key("Fix it (#512)"), "Fix it");
    }
}

/// The agent of each chat in `chats`, from the session registry.
async fn session_agents(chats: &[ChatHit]) -> std::collections::HashMap<(String, String), String> {
    let mut out = std::collections::HashMap::new();
    for chat in chats {
        let key = (chat.project.clone(), chat.session.clone());
        if out.contains_key(&key) {
            continue;
        }
        let Ok(pool) = crate::project_store::open_project_pool(Path::new(&chat.project)).await
        else {
            continue;
        };
        let agent: Option<Option<String>> = sqlx::query_scalar(
            "SELECT agent FROM ax_session WHERE project_id = ? AND session_id = ?",
        )
        .bind(&chat.project)
        .bind(&chat.session)
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten();
        if let Some(Some(agent)) = agent {
            out.insert(key, agent);
        }
    }
    out
}

/// Ends an answer that holds this project only.
const OTHER_FOLDERS_HINT: &str =
    "\nThis project only. Other projects and folders: ax history --all (ax_history allProjects).\n";

/// A history question as CLI and MCP take it.
#[derive(Debug, Clone, Default)]
pub struct HistoryAsk {
    pub query: Option<String>,
    pub since: Option<String>,
    pub until: Option<String>,
    pub limit: Option<usize>,
    pub archive: bool,
    pub now_ms: i64,
    /// Only this agent's chats (`claude`, `copilot`, `cursor`, ...).
    pub agent: Option<String>,
    /// Only this session or chat id.
    pub session: Option<String>,
    /// Only chats and commits of folders whose path holds this text.
    pub folder: Option<String>,
    /// Only commits whose hash starts with, or whose subject holds, this text.
    pub commit: Option<String>,
    /// Chats and commits of every project and folder on this machine. Without
    /// it the answer holds this project only: what was said in another folder
    /// stays there. A `folder` filter does not widen it: without this flag
    /// it narrows the answer inside this project.
    pub all_folders: bool,
    /// The previous page's `nextCursor`: the overview gives the page before it.
    pub cursor: Option<String>,
}

impl HistoryAsk {
    /// Whether chats and commits of other folders may be in the answer.
    fn every_folder(&self) -> bool {
        self.all_folders
    }

    fn has_filters(&self) -> bool {
        self.agent.is_some()
            || self.session.is_some()
            || self.folder.is_some()
            || self.commit.is_some()
    }

    fn chat_matches(
        &self,
        project: &str,
        session: &str,
        agent: Option<&str>,
        source_dir: Option<&str>,
    ) -> bool {
        let lower = |t: &str| t.to_lowercase();
        if let Some(want) = &self.agent {
            if !agent.is_some_and(|a| lower(a).contains(&lower(want))) {
                return false;
            }
        }
        if let Some(want) = &self.session {
            if session != want {
                return false;
            }
        }
        if let Some(want) = &self.folder {
            let want = lower(want);
            if !lower(project).contains(&want)
                && !source_dir.is_some_and(|d| lower(d).contains(&want))
            {
                return false;
            }
        }
        // A commit filter asks about commits: chats are kept only without it.
        self.commit.is_none() || self.agent.is_some() || self.session.is_some()
    }

    fn commit_matches(&self, commit: &OverviewCommit) -> bool {
        if self.agent.is_some() || self.session.is_some() {
            // Commits carry no agent or chat.
            return self.commit.is_some() && self.commit_text_matches(commit);
        }
        self.commit.is_none() || self.commit_text_matches(commit)
    }

    fn commit_text_matches(&self, commit: &OverviewCommit) -> bool {
        let Some(want) = &self.commit else {
            return true;
        };
        let want = want.trim().to_lowercase();
        commit.hash.to_lowercase().starts_with(&want)
            || commit.subject.to_lowercase().contains(&want)
    }
}

/// The answer to a history question: text, and the same as JSON.
/// The work tracker events of the project between two moments (ms), newest first.
async fn tracker_events(
    root: &Path,
    since_ms: i64,
    until_ms: i64,
) -> Vec<crate::tracker::TrackEvent> {
    let Ok(pool) = crate::project_store::open_project_pool(root).await else {
        return Vec::new();
    };
    crate::tracker::events_between(&pool, root, since_ms, until_ms, 500)
        .await
        .unwrap_or_default()
}

/// The history of one tracked entity when `query` is a tracker key.
async fn tracker_history(root: &Path, query: &str, limit: Option<usize>) -> Option<HistoryAnswer> {
    let query = query.trim();
    if !(query.starts_with("pr:") || query.starts_with("wi:")) || query.contains(' ') {
        return None;
    }
    let key = crate::tracker::EntityKey::parse(query).ok()?;
    let pool = crate::project_store::open_project_pool(root).await.ok()?;
    let found = crate::tracker::history(&pool, root, &key, &[], limit.map(|l| l as i64))
        .await
        .ok()?;
    let (text, value) = match found {
        None => (
            format!("{} is not tracked (ax_track put stores it).", key.text()),
            serde_json::json!({ "entries": [], "count": 0, "tracker": [] }),
        ),
        Some((name, events)) => {
            let lines: Vec<String> = events.iter().map(crate::tracker::event_line).collect();
            (
                if lines.is_empty() {
                    format!("No events of {name}.")
                } else {
                    format!("History of {name}:\n{}", lines.join("\n"))
                },
                serde_json::json!({ "entries": [], "count": events.len(), "key": name, "tracker": events }),
            )
        }
    };
    Some(HistoryAnswer { text, value })
}

#[derive(Debug, Clone)]
pub struct HistoryAnswer {
    pub text: String,
    pub value: serde_json::Value,
}

/// Answer a history question for the project in `memory_pool`/`root`:
/// a period without a topic gives the overview of every chat and commit in it;
/// a topic gives its turns and commits, and the chats about it in any folder.
pub async fn answer_history(
    memory_pool: &SqlitePool,
    root: &Path,
    ask: &HistoryAsk,
) -> Result<HistoryAnswer, String> {
    let plan = plan_history(
        ask.query.as_deref(),
        ask.since.as_deref(),
        ask.until.as_deref(),
        ask.now_ms,
    )?;
    match plan {
        HistoryPlan::Overview { since_ms, until_ms } => {
            let limit = ask.limit.unwrap_or(500).clamp(1, 2000);
            // This project's chats and commits; every project and folder on request.
            let scope = (!ask.every_folder()).then_some(root);
            let value: serde_json::Value = serde_json::from_str(
                &overview_page(
                    scope,
                    since_ms,
                    until_ms,
                    limit,
                    true,
                    ask.cursor.as_deref(),
                )
                .await?,
            )
            .map_err(|e| e.to_string())?;
            let mut value = value;
            let mut chats: Vec<OverviewChat> =
                serde_json::from_value(value["chats"].clone()).unwrap_or_default();
            let mut commits: Vec<OverviewCommit> =
                serde_json::from_value(value["commits"].clone()).unwrap_or_default();
            if ask.has_filters() {
                chats.retain(|c| {
                    ask.chat_matches(
                        &c.project,
                        &c.session,
                        c.agent.as_deref(),
                        c.source_dir.as_deref(),
                    )
                });
                commits.retain(|c| ask.commit_matches(c));
                if let Some(want) = &ask.folder {
                    let want = want.to_lowercase();
                    commits.retain(|c| {
                        c.folder
                            .as_deref()
                            .is_some_and(|f| f.to_lowercase().contains(&want))
                    });
                }
                value["chats"] = serde_json::to_value(&chats).unwrap_or_default();
                value["commits"] = serde_json::to_value(&commits).unwrap_or_default();
            }
            value["remote"] = serde_json::json!(ax_memory::commit_show::repo_remote(root));
            let mut text =
                format_overview(&chats, &commits, since_ms, until_ms, ask.every_folder());
            if let Some(cursor) = value["nextCursor"].as_str() {
                text.push_str(&more_line(limit, cursor));
            }
            if !ask.every_folder() {
                text.push_str(OTHER_FOLDERS_HINT);
            }
            // Work tracker events of the period: pull requests and work items.
            let tracked = tracker_events(root, since_ms, until_ms).await;
            if !tracked.is_empty() {
                text.push_str("\nTracked pull requests and work items:\n");
                for e in tracked.iter().take(50) {
                    text.push_str(&format!("- {}\n", crate::tracker::event_line(e)));
                }
                value["tracker"] = serde_json::to_value(&tracked).unwrap_or_default();
            }
            // "Staat er iets over oplevering vandaag?": what was delivered, by feature, first.
            if ask.query.as_deref().is_some_and(asks_for_delivery) {
                let place = root.to_path_buf();
                let delivered = tokio::task::spawn_blocking(move || {
                    delivered_by_feature(&place, since_ms, until_ms)
                })
                .await
                .unwrap_or_default();
                text = format!(
                    "{}\n{text}",
                    format_delivered(&delivered, since_ms, until_ms)
                );
                value["delivered"] = serde_json::to_value(&delivered).unwrap_or_default();
            }
            Ok(HistoryAnswer { text, value })
        }
        HistoryPlan::Search {
            query,
            since_ms,
            until_ms,
        } => {
            // A tracker key (`pr:website/120876`, `wi:Platform/1145699`): its events.
            if let Some(answer) = tracker_history(root, &query, ask.limit).await {
                return Ok(answer);
            }
            // A topic in words ("informatie over het animeren van de icons in de
            // sidebar") is searched by its content over every source; a path, a
            // symbol, an id or a filtered ask keeps the lookup by words below.
            let topic = crate::topic_search::clean_topic(&query);
            // Praise and refinement words ("heel erg leuk, maar ik bedoel…") are no
            // topic: say so, never search them word by word.
            if !ask.has_filters()
                && !is_lookup(&query)
                && (topic.is_empty() || crate::system_ask::is_contentless(&query))
            {
                let text = format!(
                    "\"{}\" names no subject to search for. Nothing was searched. Ask about a subject, a period or a file, or ask the earlier question again with what you meant.",
                    query.trim()
                );
                let value = serde_json::json!({
                    "entries": [],
                    "count": 0,
                    "chats": [],
                    "findings": [],
                    "searched": [],
                    "nothingRelevant": true,
                    "noTopic": true,
                });
                return Ok(HistoryAnswer { text, value });
            }
            if !ask.has_filters() && !is_lookup(&query) {
                let usage = crate::store::open_pool().await.ok();
                let sources = crate::topic_search::Sources {
                    memory: Some(memory_pool),
                    chats: usage.as_ref(),
                    every_folder: ask.every_folder(),
                    root,
                };
                return Ok(answer_topic(&sources, &topic, since_ms, until_ms).await);
            }
            let limit = ask.limit.unwrap_or(20).clamp(1, 50);
            let history_query = ax_memory::HistoryQuery {
                query: query.clone(),
                since_ms,
                until_ms,
                limit,
                archive: ask.archive,
            };
            let entries = ax_memory::history(memory_pool, root, &history_query)
                .await
                .map_err(|e| e.to_string())?;
            // This project's chats; those of every folder on request.
            let own = crate::context_cache::project_scope(root);
            let scope = (!ask.every_folder()).then_some(own.as_str());
            let mut chats = chat_hits(scope, &query, since_ms, until_ms, limit.min(10))
                .await
                .unwrap_or_default();
            let mut entries = entries;
            if ask.has_filters() {
                let agents = session_agents(&chats).await;
                chats.retain(|c| {
                    let agent = agents.get(&(c.project.clone(), c.session.clone()));
                    ask.chat_matches(&c.project, &c.session, agent.map(String::as_str), None)
                });
                // Turns and commits of this project: a commit filter keeps the
                // commits it names and the turns that made them; agent and
                // session filters leave the chats only.
                if ask.agent.is_some() || ask.session.is_some() {
                    entries.clear();
                } else if let Some(want) = &ask.commit {
                    let want = want.trim().to_lowercase();
                    entries.retain(|e| {
                        let named = |h: &String| h.to_lowercase().starts_with(&want);
                        (e.kind == "commit"
                            && (e.id.to_lowercase().starts_with(&want)
                                || e.title.to_lowercase().contains(&want)))
                            || e.commits.iter().any(named)
                            || e.commits_after.iter().any(named)
                    });
                }
            }
            record_found_chats(root, &chats).await;
            let listing = ax_memory::format_history(&entries, 600);
            let chat_text = format_chat_hits(&chats, ask.every_folder());
            let text = if entries.is_empty() && !chat_text.is_empty() {
                chat_text
            } else if chat_text.is_empty() {
                listing
            } else {
                format!("{listing}\n\n{chat_text}")
            };
            Ok(HistoryAnswer {
                text,
                value: serde_json::json!({
                    "entries": entries,
                    "count": entries.len(),
                    "chats": chats,
                    "remote": ax_memory::commit_show::repo_remote(root),
                }),
            })
        }
    }
}

/// The lookup by loose words that topic questions used before the topic search
/// (turns and HEAD commits holding the words, chats holding half of them), as
/// ordered (id, title) pairs. Kept for the retrieval evaluation's baseline.
pub async fn word_search(
    memory_pool: &SqlitePool,
    usage_pool: &SqlitePool,
    root: &Path,
    query: &str,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
) -> Vec<(String, String)> {
    let history_query = ax_memory::HistoryQuery {
        query: query.to_string(),
        since_ms,
        until_ms,
        limit: 20,
        archive: false,
    };
    let mut out: Vec<(String, String)> = ax_memory::history(memory_pool, root, &history_query)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|e| (e.id, e.title))
        .collect();
    let chats = chat_hits_with(usage_pool, None, query, since_ms, until_ms, 10)
        .await
        .unwrap_or_default();
    out.extend(chats.into_iter().map(|c| (c.session, c.snippet)));
    out
}

/// A query that names a file, symbol, commit or turn rather than a topic.
fn is_lookup(query: &str) -> bool {
    let q = query.trim();
    q.contains('/')
        || q.contains('\\')
        || q.contains("::")
        || q.starts_with("turn-")
        || (q.split_whitespace().count() == 1
            && (q.contains('.') || q.contains('_') || q.chars().any(|c| c.is_ascii_digit())))
}

fn period_words(since_ms: Option<i64>, until_ms: Option<i64>) -> Option<String> {
    match (since_ms, until_ms) {
        (None, None) => None,
        (Some(s), None) => Some(format!("since {}", local(s, "%Y-%m-%d"))),
        (None, Some(u)) => Some(format!("until {}", local(u, "%Y-%m-%d"))),
        (Some(s), Some(u)) => Some(format!(
            "{} – {}",
            local(s, "%Y-%m-%d"),
            local(u, "%Y-%m-%d")
        )),
    }
}

/// A topic question answered from every source: the ask, the spec or rule, the
/// commits, then chats, Vault, project memory and docs. A period the caller gave
/// that holds nothing about the topic is widened to all time, and the answer says so.
pub async fn answer_topic(
    sources: &crate::topic_search::Sources<'_>,
    topic: &crate::topic_search::Topic,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
) -> HistoryAnswer {
    use crate::topic_search::{search_topic, FindingKind};
    let mut found = search_topic(sources, topic, since_ms, until_ms).await;
    let mut period = period_words(since_ms, until_ms);
    // A spec or doc holds at any time; the period found nothing that happened in it.
    let happened = found
        .findings
        .iter()
        .any(|f| !crate::topic_search::timeless(f.kind));
    if !happened && period.is_some() {
        // The person named the period: what in it holds part of the topic comes
        // before all time. "Wat heb ik je gisterochtend gevraagd over de
        // embedding-modellen?" found nothing with both words on 2026-12-12 and
        // listed today's echoes of the question; that morning's message said
        // "modellen" only (2026-12-13 end-to-end run).
        let relaxed = crate::topic_search::Topic {
            relaxed: true,
            ..topic.clone()
        };
        let near = search_topic(sources, &relaxed, since_ms, until_ms).await;
        let near_happened = near
            .findings
            .iter()
            .any(|f| !crate::topic_search::timeless(f.kind));
        if near_happened {
            found = near;
        }
    }
    let happened = found
        .findings
        .iter()
        .any(|f| !crate::topic_search::timeless(f.kind));
    if !happened && period.is_some() {
        let mut wide = search_topic(sources, topic, None, None).await;
        if wide.findings.len() > found.findings.len() {
            wide.widened = true;
            found = wide;
        } else if found.findings.is_empty() {
            // Nothing at any time: say so for all time.
            period = None;
        }
    }
    let text = crate::topic_search::format_findings(topic, &found, period.as_deref());
    let mut entries: Vec<ax_memory::HistoryEntry> = Vec::new();
    let mut chats: Vec<ChatHit> = Vec::new();
    for f in &found.findings {
        match f.kind {
            FindingKind::Commit => entries.push(ax_memory::HistoryEntry {
                at_ms: f.at_ms,
                kind: "commit".into(),
                id: f.id.clone(),
                title: f.title.clone(),
                outcome: None,
                files: Vec::new(),
                commits: Vec::new(),
                commits_after: Vec::new(),
                request_id: None,
            }),
            FindingKind::Ask | FindingKind::Turn if f.project.is_none() => {
                entries.push(ax_memory::HistoryEntry {
                    at_ms: f.at_ms,
                    kind: "turn".into(),
                    id: f.id.clone(),
                    title: f.title.clone(),
                    outcome: (f.kind == FindingKind::Turn).then(|| f.snippet.clone()),
                    files: Vec::new(),
                    commits: Vec::new(),
                    commits_after: Vec::new(),
                    request_id: None,
                })
            }
            FindingKind::Ask | FindingKind::Chat => chats.push(ChatHit {
                at_ms: f.at_ms,
                project: f.project.clone().unwrap_or_default(),
                session: f.id.clone(),
                kind: if f.kind == FindingKind::Ask {
                    "user".into()
                } else {
                    "assistant".into()
                },
                snippet: if f.kind == FindingKind::Ask {
                    f.title.clone()
                } else {
                    f.snippet.clone()
                },
                score: f.score,
            }),
            _ => {}
        }
    }
    // A turn found by its topic still says what it changed: its files, its
    // commits and its request id come from the turn memory.
    let mut text = text;
    if let Some(pool) = sources.memory {
        let mut made: Vec<String> = Vec::new();
        for entry in entries.iter_mut().filter(|e| e.kind == "turn") {
            let Ok(Some(full)) = ax_memory::history_entry(pool, &entry.id).await else {
                continue;
            };
            entry.files = full.files;
            entry.commits = full.commits;
            entry.request_id = full.request_id;
            if entry.outcome.is_none() {
                entry.outcome = full.outcome;
            }
            if !entry.commits.is_empty() {
                made.push(format!("  {}: {}", entry.id, entry.commits.join(", ")));
            }
        }
        if !made.is_empty() {
            text.push_str("\n\nCommits made in these turns:\n");
            text.push_str(&made.join("\n"));
        }
    }
    record_found_chats(sources.root, &chats).await;
    HistoryAnswer {
        text,
        value: serde_json::json!({
            "entries": entries,
            "count": entries.len(),
            "chats": chats,
            "topic": topic,
            "findings": found.findings,
            "searched": found.searched,
            "widened": found.widened,
            "retrieval": found.retrieval,
            "nothingRelevant": found.findings.is_empty(),
            "remote": ax_memory::commit_show::repo_remote(sources.root),
        }),
    }
}

#[cfg(test)]
mod filter_tests {
    use super::*;

    fn commit(hash: &str, subject: &str, folder: &str) -> OverviewCommit {
        OverviewCommit {
            at_ms: 1,
            hash: hash.into(),
            subject: subject.into(),
            folder: Some(folder.into()),
            remote: None,
        }
    }

    /// Gary, 2026-12-18: "Lekken moet je fixen". A folder filter narrows; only
    /// the every-folder flag reaches another project.
    #[test]
    fn a_folder_filter_alone_stays_inside_the_project() {
        let ask = HistoryAsk {
            folder: Some("ax".into()),
            ..HistoryAsk::default()
        };
        assert!(!ask.every_folder());
        let ask = HistoryAsk {
            all_folders: true,
            ..ask
        };
        assert!(ask.every_folder());
    }

    #[test]
    fn agent_session_folder_and_commit_filters() {
        let ask = HistoryAsk {
            agent: Some("Copilot".into()),
            ..Default::default()
        };
        assert!(ask.chat_matches("/p", "s", Some("copilot"), None));
        assert!(!ask.chat_matches("/p", "s", Some("claude"), None));
        assert!(!ask.chat_matches("/p", "s", None, None));
        // Commits carry no agent: an agent filter leaves them out.
        assert!(!ask.commit_matches(&commit("abc1234", "Fix", "/p")));

        let ask = HistoryAsk {
            folder: Some("ax-validator".into()),
            ..Default::default()
        };
        assert!(ask.chat_matches("/Users/g/io", "s", None, Some("/Users/g/io/ax-validator")));
        assert!(!ask.chat_matches("/Users/g/io", "s", None, Some("/Users/g/io/ax")));

        let ask = HistoryAsk {
            session: Some("s1".into()),
            ..Default::default()
        };
        assert!(ask.chat_matches("/p", "s1", None, None));
        assert!(!ask.chat_matches("/p", "s2", None, None));

        let ask = HistoryAsk {
            commit: Some("D3A2".into()),
            ..Default::default()
        };
        assert!(ask.commit_matches(&commit("d3a22b86", "XML", "/p")));
        assert!(ask.commit_matches(&commit("ffff", "Merge d3a2 fix", "/p")));
        assert!(!ask.commit_matches(&commit("ffff", "other", "/p")));
        // A commit filter asks about commits, not chats.
        assert!(!ask.chat_matches("/p", "s", None, None));
        assert!(!HistoryAsk::default().has_filters());
    }
}

//! Event sources that ax watches itself: new spec and plan revisions,
//! approvals, memory changes and the Git commits of the project. The
//! scheduler calls [`poll`] on each tick; what changed since the last call
//! becomes events.
//!
//! A change a run made carries that run as its cause (SPEC-09 C5), so the
//! self-trigger and depth checks of event triggers apply to it:
//!
//! - a commit that a run made in its own worktree (recorded when the run
//!   ends, see [`mark_worktree_commits`]), or else a commit whose message has
//!   an `Ax-Run: <run id>` trailer naming a stored run (a trailer is trusted
//!   text; see [`commit_cause`]);
//! - a spec or plan revision, an approval or a memory write made while a
//!   run's MCP server or `ax` command handled the call: the caller opens a
//!   [`WriteWindow`] before the write and attributes what appeared after it.
//!
//! Each attribution is a row in `orch_write_marks` (source, position, run);
//! [`poll`] reads it when it turns that change into an event.

use crate::error::Result;
use crate::events::{self, Event, NewEvent};
use crate::runs::{self, now_ms};
use crate::schema::ensure_schema;
use serde_json::json;
use sqlx::{Row, SqlitePool};
use std::path::Path;

const BATCH: i64 = 200;

/// The sources [`poll`] keeps a position for.
const SOURCES: [&str; 5] = ["specs", "plans", "approvals", "memory", "git"];

/// The row sources a [`WriteWindow`] watches: (source, table).
const ROW_SOURCES: [(&str, &str); 3] = [
    ("specs", "spec_revisions"),
    ("plans", "plan_revisions"),
    ("approvals", "approval_events"),
];

async fn table_exists(pool: &SqlitePool, table: &str) -> Result<bool> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")
            .bind(table)
            .fetch_optional(pool)
            .await?;
    Ok(found.is_some())
}

/// The stored position of one source, or `None` before its first poll.
async fn cursor(pool: &SqlitePool, source: &str) -> Result<Option<String>> {
    runs::flag(pool, &format!("source.{source}")).await
}

async fn advance(pool: &SqlitePool, source: &str, value: &str) -> Result<()> {
    runs::set_flag(pool, &format!("source.{source}"), value).await
}

/// Forget every source position, so the next [`poll`] starts from the
/// newest change and emits nothing for what happened before (SPEC-09 C11):
/// the module was off or the kill switch was on, and that backlog must not
/// start agents now.
pub async fn skip_to_now(pool: &SqlitePool) -> Result<()> {
    ensure_schema(pool).await?;
    for source in SOURCES {
        sqlx::query("DELETE FROM orch_flags WHERE key = ?1")
            .bind(format!("source.{source}"))
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Call before [`poll`] with the time the module was last switched on: when
/// it differs from the one seen before, the module was switched off and on
/// again since, and the positions move to now ([`skip_to_now`]), as
/// `cancel_stale_queued` does for queued runs. The first call only records it.
pub async fn resume_after_enable(pool: &SqlitePool, enabled_at: Option<i64>) -> Result<bool> {
    let Some(enabled_at) = enabled_at else {
        return Ok(false);
    };
    let seen = runs::flag(pool, "source.enabled_at").await?;
    if seen.as_deref() == Some(enabled_at.to_string().as_str()) {
        return Ok(false);
    }
    if seen.is_some() {
        skip_to_now(pool).await?;
    }
    runs::set_flag(pool, "source.enabled_at", &enabled_at.to_string()).await?;
    Ok(seen.is_some())
}

/// Record that `run_id` made the change at `position` of `source`.
pub async fn mark(pool: &SqlitePool, source: &str, position: &str, run_id: &str) -> Result<()> {
    ensure_schema(pool).await?;
    sqlx::query(
        "INSERT OR REPLACE INTO orch_write_marks (source, position, run_id, at)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(source)
    .bind(position)
    .bind(run_id)
    .bind(now_ms())
    .execute(pool)
    .await?;
    Ok(())
}

/// The run that made the change at `position` of `source`, while that run
/// is stored (a pruned run causes nothing).
async fn marked(pool: &SqlitePool, source: &str, position: &str) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT m.run_id FROM orch_write_marks m JOIN orch_runs r ON r.id = m.run_id
         WHERE m.source = ?1 AND m.position = ?2",
    )
    .bind(source)
    .bind(position)
    .fetch_optional(pool)
    .await?)
}

/// What the attributable tables held before a call that may write them.
/// Open it before a call made for a run, then [`WriteWindow::attribute`]
/// what appeared: spec and plan revisions, approvals and memory writes.
///
/// Known limit: the window sees rows, not writers. A write by another
/// process (a person in ax-admin, another run's server) between open and
/// attribute is attributed to this run as well. That errs on the safe side:
/// such an event is held back as the run's own (self-trigger) or counts one
/// hop deeper; it never starts an extra run. It can keep a person's change in
/// that window from triggering this run's own agent.
#[derive(Debug, Clone, Default)]
pub struct WriteWindow {
    rows: Vec<(&'static str, &'static str, Option<i64>)>,
    /// The newest `updated_at` of `memories` and the ids that had it.
    memory: Option<(i64, Vec<String>)>,
}

impl WriteWindow {
    pub async fn open(pool: &SqlitePool) -> Result<WriteWindow> {
        let mut window = WriteWindow::default();
        for (source, table) in ROW_SOURCES {
            let newest: Option<i64> = if table_exists(pool, table).await? {
                sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                    "SELECT MAX(rowid) FROM {table}"
                )))
                .fetch_one(pool)
                .await?
            } else {
                None
            };
            window.rows.push((source, table, newest));
        }
        if table_exists(pool, "memories").await? {
            let newest: Option<i64> = sqlx::query_scalar("SELECT MAX(updated_at) FROM memories")
                .fetch_one(pool)
                .await?;
            if let Some(newest) = newest {
                let ids: Vec<String> =
                    sqlx::query_scalar("SELECT id FROM memories WHERE updated_at = ?1")
                        .bind(newest)
                        .fetch_all(pool)
                        .await?;
                window.memory = Some((newest, ids));
            }
        }
        Ok(window)
    }

    /// Attribute to `run_id` every change made since [`WriteWindow::open`].
    /// Returns how many were marked.
    pub async fn attribute(&self, pool: &SqlitePool, run_id: &str) -> Result<usize> {
        let mut marked = 0;
        for (source, table, before) in &self.rows {
            if !table_exists(pool, table).await? {
                continue;
            }
            let rows: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT rowid FROM {table} WHERE rowid > ?1 ORDER BY rowid LIMIT 1000"
            )))
            .bind(before.unwrap_or(0))
            .fetch_all(pool)
            .await?;
            for rowid in rows {
                mark(pool, source, &rowid.to_string(), run_id).await?;
                marked += 1;
            }
        }
        if table_exists(pool, "memories").await? {
            // An empty or missing table before the call: every row is new.
            let (newest, ids) = self.memory.clone().unwrap_or((i64::MIN, Vec::new()));
            let rows: Vec<(String, i64)> = sqlx::query_as(
                "SELECT id, updated_at FROM memories WHERE updated_at >= ?1
                 ORDER BY updated_at, id LIMIT 1000",
            )
            .bind(newest)
            .fetch_all(pool)
            .await?;
            for (id, updated_at) in rows {
                if updated_at == newest && ids.contains(&id) {
                    continue;
                }
                mark(pool, "memory", &memory_position(updated_at, &id), run_id).await?;
                marked += 1;
            }
        }
        Ok(marked)
    }
}

fn memory_position(updated_at: i64, id: &str) -> String {
    format!("{updated_at}:{id}")
}

/// `new` with its cause: the run marked for `position` of `source`.
async fn caused(
    pool: &SqlitePool,
    source: &str,
    position: &str,
    mut new: NewEvent,
) -> Result<NewEvent> {
    new.causation_run = marked(pool, source, position).await?;
    Ok(new)
}

/// One table-backed source. On the first poll the position is set to the
/// newest row and nothing is emitted, so old history does not start agents.
/// The position moves past each row only after its event is stored.
async fn poll_rows(
    pool: &SqlitePool,
    source: &str,
    table: &str,
    newest: &'static str,
    rows: &'static str,
    event: impl Fn(&sqlx::sqlite::SqliteRow) -> Result<NewEvent>,
) -> Result<Vec<Event>> {
    if !table_exists(pool, table).await? {
        return Ok(Vec::new());
    }
    let Some(position) = cursor(pool, source).await? else {
        let latest: Option<i64> = sqlx::query_scalar(newest).fetch_one(pool).await?;
        advance(pool, source, &latest.unwrap_or(0).to_string()).await?;
        return Ok(Vec::new());
    };
    let position: i64 = position.parse().unwrap_or(0);
    let found = sqlx::query(rows)
        .bind(position)
        .bind(BATCH)
        .fetch_all(pool)
        .await?;
    let mut emitted = Vec::new();
    for row in &found {
        let reached = row.try_get::<i64, _>("position")?;
        let new = caused(pool, source, &reached.to_string(), event(row)?).await?;
        emitted.push(events::emit(pool, new).await?);
        advance(pool, source, &reached.to_string()).await?;
    }
    Ok(emitted)
}

/// `memory.changed` for each memory written since the last poll. The
/// position is `(updated_at, id)`, so rows that share a time across two
/// batches are all seen (SPEC-09 U9).
async fn poll_memory(pool: &SqlitePool) -> Result<Vec<Event>> {
    if !table_exists(pool, "memories").await? {
        return Ok(Vec::new());
    }
    let Some(position) = cursor(pool, "memory").await? else {
        let latest: Option<(i64, String)> = sqlx::query_as(
            "SELECT updated_at, id FROM memories ORDER BY updated_at DESC, id DESC LIMIT 1",
        )
        .fetch_optional(pool)
        .await?;
        let start = latest
            .map(|(at, id)| memory_position(at, &id))
            .unwrap_or_else(|| memory_position(i64::MIN, ""));
        advance(pool, "memory", &start).await?;
        return Ok(Vec::new());
    };
    // An older build stored the time alone.
    let (after_at, after_id) = match position.split_once(':') {
        Some((at, id)) => (at.parse().unwrap_or(i64::MIN), id.to_string()),
        None => (
            position.parse().unwrap_or(i64::MIN),
            "\u{10ffff}".to_string(),
        ),
    };
    let found = sqlx::query(
        "SELECT updated_at, id, kind, title FROM memories
         WHERE updated_at > ?1 OR (updated_at = ?1 AND id > ?2)
         ORDER BY updated_at, id LIMIT ?3",
    )
    .bind(after_at)
    .bind(&after_id)
    .bind(BATCH)
    .fetch_all(pool)
    .await?;
    let mut emitted = Vec::new();
    for row in &found {
        let id: String = row.try_get("id")?;
        let updated_at: i64 = row.try_get("updated_at")?;
        let position = memory_position(updated_at, &id);
        let new = NewEvent {
            r#type: "memory.changed".into(),
            source: "ax".into(),
            payload: json!({
                "id": id,
                "kind": row.try_get::<Option<String>, _>("kind")?,
                "title": row.try_get::<Option<String>, _>("title")?,
            }),
            dedupe_key: Some(format!("memory.changed:{id}:{updated_at}")),
            causation_run: None,
        };
        let new = caused(pool, "memory", &position, new).await?;
        emitted.push(events::emit(pool, new).await?);
        advance(pool, "memory", &position).await?;
    }
    Ok(emitted)
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|text| !text.is_empty())
}

/// The runs the `Ax-Run:` trailers of commit `revision` name, in order.
fn trailer_runs(root: &Path, revision: &str) -> Vec<String> {
    git(
        root,
        &[
            "show",
            "-s",
            "--format=%(trailers:key=Ax-Run,valueonly,separator=%x0A)",
            revision,
        ],
    )
    .map(|text| {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

/// The run that caused commit `revision` (SPEC-09 C5). The worktree mark
/// wins: ax records it for the run that made the commit in its own worktree.
/// For a commit no run marked, an `Ax-Run:` trailer that names a stored run
/// makes that run the cause, whenever the commit was made: a commit a person
/// rebases, squashes or cherry-picks gets a new hash and a later time, and
/// its trailer still keeps the run's agent from triggering itself. Of
/// several named runs (a squash) the one with the greatest event depth is
/// the cause, the latest started on a tie, so naming a shallow run as well
/// cannot lower the depth.
///
/// A trailer is trusted text: whoever can commit can name any run. That can
/// only hold a run back (self-trigger, depth) or make the event deeper; it
/// never starts a run.
async fn commit_cause(pool: &SqlitePool, root: &Path, revision: &str) -> Result<Option<String>> {
    if let Some(run) = marked(pool, "git", revision).await? {
        return Ok(Some(run));
    }
    let mut cause: Option<runs::Run> = None;
    for named in trailer_runs(root, revision) {
        let run = match runs::get_run(pool, &named).await {
            Ok(run) => run,
            Err(crate::Error::NotFound { .. }) => continue,
            Err(error) => return Err(error),
        };
        let rank = |run: &runs::Run| (run.event_depth, run.started_at, run.created_at);
        if cause.as_ref().is_none_or(|best| rank(&run) > rank(best)) {
            cause = Some(run);
        }
    }
    Ok(cause.map(|run| run.id))
}

/// The most commits one poll turns into events; a larger jump emits the
/// newest ones.
const GIT_BATCH: usize = 50;

/// A `git.commit` event for each commit the head of the project gained,
/// oldest first. The position moves to each commit only after its event is
/// stored, so a failed emit loses nothing (SPEC-09 U9).
async fn poll_git(pool: &SqlitePool, root: &Path) -> Result<Vec<Event>> {
    if !root.join(".git").exists() {
        return Ok(Vec::new());
    }
    let Some(head) = git(root, &["rev-parse", "HEAD"]) else {
        return Ok(Vec::new());
    };
    let previous = cursor(pool, "git").await?;
    if previous.as_deref() == Some(head.as_str()) {
        return Ok(Vec::new());
    }
    let Some(previous) = previous else {
        advance(pool, "git", &head).await?;
        return Ok(Vec::new());
    };
    let range = format!("{previous}..{head}");
    let limit = format!("--max-count={GIT_BATCH}");
    // A head that is not a descendant (a reset, another branch) or a
    // previous commit that is gone: the new head alone.
    let commits: Vec<String> = git(root, &["rev-list", "--reverse", &limit, &range])
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_else(|| vec![head.clone()]);
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let mut emitted = Vec::new();
    let mut before = previous;
    for revision in commits {
        let mut new = NewEvent {
            r#type: "git.commit".into(),
            source: "ax".into(),
            payload: json!({ "branch": branch, "revision": revision, "previous": before }),
            dedupe_key: Some(format!("git.commit:{revision}")),
            causation_run: None,
        };
        new.causation_run = commit_cause(pool, root, &revision).await?;
        emitted.push(events::emit(pool, new).await?);
        advance(pool, "git", &revision).await?;
        before = revision;
    }
    if before != head {
        advance(pool, "git", &head).await?;
    }
    Ok(emitted)
}

/// Mark the commits a run made in its worktree as that run's (SPEC-09 C5):
/// those reachable from the worktree's head and not from `base`, the
/// project's head when the worktree was made. Called when the run ends,
/// before its worktree is removed. When such a commit later reaches the
/// project's head (merged with its own hash), its `git.commit` event is
/// caused by the run. A commit copied with a new hash (rebase, squash,
/// cherry-pick) is not recognised by its mark; its `Ax-Run:` trailer is.
pub async fn mark_worktree_commits(
    pool: &SqlitePool,
    run_id: &str,
    worktree: &Path,
    base: &str,
) -> Result<usize> {
    let limit = format!("--max-count={}", GIT_BATCH * 4);
    let not_base = format!("^{base}");
    let Some(text) = git(worktree, &["rev-list", &limit, "HEAD", &not_base]) else {
        return Ok(0);
    };
    let mut marked = 0;
    for revision in text.lines().filter(|line| !line.is_empty()) {
        mark(pool, "git", revision, run_id).await?;
        marked += 1;
    }
    Ok(marked)
}

/// Look at every source once and record what changed as events:
/// `spec.updated`, `plan.updated`, `spec.approved`, `plan.approved`,
/// `memory.changed` and `git.commit`.
///
/// While the kill switch is on, no source is read and no position moves:
/// a change made meanwhile never becomes an event, and turning the switch
/// off moves the positions to now ([`skip_to_now`]), so the next poll
/// starts from there (SPEC-09 C11, U8; review 09 round 8). This is the one
/// guard for every caller (the service's events step and `--once`).
pub async fn poll(pool: &SqlitePool, project_root: &Path) -> Result<Vec<Event>> {
    ensure_schema(pool).await?;
    if runs::kill_switch(pool).await? {
        return Ok(Vec::new());
    }
    let mut emitted = Vec::new();
    emitted.extend(
        poll_rows(
            pool,
            "specs",
            "spec_revisions",
            "SELECT MAX(rowid) FROM spec_revisions",
            "SELECT rowid AS position, spec_id, version, status, source FROM spec_revisions
             WHERE rowid > ?1 ORDER BY rowid LIMIT ?2",
            |row| {
                let id: String = row.try_get("spec_id")?;
                let version: i64 = row.try_get("version")?;
                Ok(NewEvent {
                    r#type: "spec.updated".into(),
                    source: "ax".into(),
                    payload: json!({
                        "id": id, "version": version,
                        "status": row.try_get::<String, _>("status")?,
                        "origin": row.try_get::<String, _>("source")?,
                    }),
                    dedupe_key: Some(format!("spec.updated:{id}:{version}")),
                    causation_run: None,
                })
            },
        )
        .await?,
    );
    emitted.extend(
        poll_rows(
            pool,
            "plans",
            "plan_revisions",
            "SELECT MAX(rowid) FROM plan_revisions",
            "SELECT rowid AS position, plan_id, version, status FROM plan_revisions
             WHERE rowid > ?1 ORDER BY rowid LIMIT ?2",
            |row| {
                let id: String = row.try_get("plan_id")?;
                let version: i64 = row.try_get("version")?;
                Ok(NewEvent {
                    r#type: "plan.updated".into(),
                    source: "ax".into(),
                    payload: json!({
                        "id": id, "version": version,
                        "status": row.try_get::<String, _>("status")?,
                    }),
                    dedupe_key: Some(format!("plan.updated:{id}:{version}")),
                    causation_run: None,
                })
            },
        )
        .await?,
    );
    emitted.extend(
        poll_rows(
            pool,
            "approvals",
            "approval_events",
            "SELECT MAX(rowid) FROM approval_events",
            "SELECT rowid AS position, artifact_kind, artifact_id, version, action FROM approval_events
             WHERE rowid > ?1 ORDER BY rowid LIMIT ?2",
            |row| {
                let kind: String = row.try_get("artifact_kind")?;
                let id: String = row.try_get("artifact_id")?;
                let version: i64 = row.try_get("version")?;
                let action: String = row.try_get("action")?;
                // Review 09-16: an earlier version approved again is a change of
                // its own, so the key names the approval row, not only the version.
                let position: i64 = row.try_get("position")?;
                let kind = if kind == "plan" { "plan" } else { "spec" };
                Ok(NewEvent {
                    r#type: format!("{kind}.approved"),
                    source: "ax".into(),
                    payload: json!({ "id": id, "version": version, "action": action }),
                    dedupe_key: Some(format!("{kind}.approved:{id}:{version}:{action}:{position}")),
                    causation_run: None,
                })
            },
        )
        .await?,
    );
    emitted.extend(poll_memory(pool).await?);
    emitted.extend(poll_git(pool, project_root).await?);
    Ok(emitted)
}

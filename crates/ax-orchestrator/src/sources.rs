//! Event sources that ax watches itself: new spec and plan revisions,
//! approvals, memory changes and the Git head of the project. The scheduler
//! calls [`poll`] on each tick; what changed since the last call becomes events.

use crate::error::Result;
use crate::events::{self, Event, NewEvent};
use crate::runs;
use crate::schema::ensure_schema;
use serde_json::json;
use sqlx::{Row, SqlitePool};
use std::path::Path;

const BATCH: i64 = 200;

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

/// One table-backed source. On the first poll the position is set to the
/// newest row and nothing is emitted, so old history does not start agents.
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
    let mut reached = position;
    for row in &found {
        reached = reached.max(row.try_get::<i64, _>("position")?);
        emitted.push(events::emit(pool, event(row)?).await?);
    }
    if reached != position {
        advance(pool, source, &reached.to_string()).await?;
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

/// Record a `git.commit` event when the head of the project moved.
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
    advance(pool, "git", &head).await?;
    let Some(previous) = previous else {
        return Ok(Vec::new());
    };
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let event = NewEvent {
        r#type: "git.commit".into(),
        source: "ax".into(),
        payload: json!({ "branch": branch, "revision": head, "previous": previous }),
        dedupe_key: Some(format!("git.commit:{head}")),
        causation_run: None,
    };
    Ok(vec![events::emit(pool, event).await?])
}

/// Look at every source once and record what changed as events:
/// `spec.updated`, `plan.updated`, `spec.approved`, `plan.approved`,
/// `memory.changed` and `git.commit`.
pub async fn poll(pool: &SqlitePool, project_root: &Path) -> Result<Vec<Event>> {
    ensure_schema(pool).await?;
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
                let kind = if kind == "plan" { "plan" } else { "spec" };
                Ok(NewEvent {
                    r#type: format!("{kind}.approved"),
                    source: "ax".into(),
                    payload: json!({ "id": id, "version": version, "action": action }),
                    dedupe_key: Some(format!("{kind}.approved:{id}:{version}:{action}")),
                    causation_run: None,
                })
            },
        )
        .await?,
    );
    emitted.extend(
        poll_rows(
            pool,
            "memory",
            "memories",
            "SELECT MAX(updated_at) FROM memories",
            "SELECT updated_at AS position, id, kind, title FROM memories
             WHERE updated_at > ?1 ORDER BY updated_at LIMIT ?2",
            |row| {
                let id: String = row.try_get("id")?;
                let position: i64 = row.try_get("position")?;
                Ok(NewEvent {
                    r#type: "memory.changed".into(),
                    source: "ax".into(),
                    payload: json!({
                        "id": id,
                        "kind": row.try_get::<Option<String>, _>("kind")?,
                        "title": row.try_get::<Option<String>, _>("title")?,
                    }),
                    dedupe_key: Some(format!("memory.changed:{id}:{position}")),
                    causation_run: None,
                })
            },
        )
        .await?,
    );
    emitted.extend(poll_git(pool, project_root).await?);
    Ok(emitted)
}

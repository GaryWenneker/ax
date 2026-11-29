//! Cross-Project Intelligence: knowledge one project chose to share with
//! others. Off unless the user turned `crossProjectAccess` on. Nothing is
//! shared by analysis or by default: a person with admin permission puts an
//! item into a named collection, and names the projects that may read it.
//! A project that is not a member reads nothing, and removing a member takes
//! effect on the next read.

use serde_json::Value;
use sqlx::{Row, SqlitePool};

use crate::error::IntelligenceError;

pub const KINDS: &[&str] = &["memory", "rule", "skill", "pattern"];
pub const REQUIRES: &str = "ax:admin";

fn storage(error: sqlx::Error) -> IntelligenceError {
    IntelligenceError::Storage(error.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct SharedItem {
    pub collection: String,
    pub kind: String,
    pub id: String,
    /// The project it came from: its provenance.
    pub owner_project: String,
    pub body: Value,
    pub shared_by: String,
    pub shared_at_ms: i64,
}

/// Who acts, for which project, with which permissions, and whether that
/// project's configuration allows cross-project access at all.
pub struct Actor<'a> {
    pub principal: &'a str,
    pub project_id: &'a str,
    pub scopes: &'a [String],
    pub cross_project_access: bool,
}

fn admin(actor: &Actor<'_>) -> Result<(), IntelligenceError> {
    if !actor.cross_project_access
        || actor.principal.is_empty()
        || !actor.scopes.iter().any(|scope| scope == REQUIRES)
    {
        return Err(IntelligenceError::PermissionDenied);
    }
    Ok(())
}

async fn is_member(
    pool: &SqlitePool,
    collection: &str,
    project_id: &str,
) -> Result<bool, IntelligenceError> {
    let row = sqlx::query("SELECT COUNT(*) AS n FROM intelligence_shared_members WHERE collection = ? AND project_id = ?")
        .bind(collection)
        .bind(project_id)
        .fetch_one(pool)
        .await
        .map_err(storage)?;
    Ok(row.get::<i64, _>("n") > 0)
}

async fn owner_of(
    pool: &SqlitePool,
    collection: &str,
) -> Result<Option<String>, IntelligenceError> {
    let row = sqlx::query("SELECT project_id FROM intelligence_shared_members WHERE collection = ? ORDER BY granted_at_ms, project_id LIMIT 1")
        .bind(collection)
        .fetch_optional(pool)
        .await
        .map_err(storage)?;
    Ok(row.map(|row| row.get("project_id")))
}

/// Put an item of the actor's own project into a collection. The first
/// project to share into a collection owns it; only the owner adds to it.
pub async fn share(
    pool: &SqlitePool,
    actor: &Actor<'_>,
    collection: &str,
    kind: &str,
    id: &str,
    body: &Value,
    now_ms: i64,
) -> Result<(), IntelligenceError> {
    admin(actor)?;
    if collection.is_empty() || id.is_empty() || !KINDS.contains(&kind) {
        return Err(IntelligenceError::ConfigInvalid {
            key: "share".into(),
            reason: "needs a collection, an id and a kind of memory, rule, skill or pattern".into(),
        });
    }
    match owner_of(pool, collection).await? {
        Some(owner) if owner != actor.project_id => {
            return Err(IntelligenceError::PermissionDenied)
        }
        Some(_) => {}
        None => {
            sqlx::query("INSERT INTO intelligence_shared_members (collection, project_id, granted_by, granted_at_ms) VALUES (?, ?, ?, ?)")
                .bind(collection)
                .bind(actor.project_id)
                .bind(actor.principal)
                .bind(now_ms)
                .execute(pool)
                .await
                .map_err(storage)?;
        }
    }
    sqlx::query(
        "INSERT OR REPLACE INTO intelligence_shared (collection, item_kind, item_id, owner_project, item_json, shared_by, shared_at_ms)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(collection)
    .bind(kind)
    .bind(id)
    .bind(actor.project_id)
    .bind(body.to_string())
    .bind(actor.principal)
    .bind(now_ms)
    .execute(pool)
    .await
    .map_err(storage)?;
    Ok(())
}

/// Let another project read a collection. Only the owning project may.
pub async fn grant(
    pool: &SqlitePool,
    actor: &Actor<'_>,
    collection: &str,
    project_id: &str,
    now_ms: i64,
) -> Result<(), IntelligenceError> {
    admin(actor)?;
    if owner_of(pool, collection).await?.as_deref() != Some(actor.project_id)
        || project_id.is_empty()
    {
        return Err(IntelligenceError::PermissionDenied);
    }
    sqlx::query("INSERT OR IGNORE INTO intelligence_shared_members (collection, project_id, granted_by, granted_at_ms) VALUES (?, ?, ?, ?)")
        .bind(collection)
        .bind(project_id)
        .bind(actor.principal)
        // After the owner's own row, so that the owner stays the first member.
        .bind(now_ms.max(1) + 1)
        .execute(pool)
        .await
        .map_err(storage)?;
    Ok(())
}

/// Take a project's access away. The owner cannot be removed this way.
pub async fn revoke(
    pool: &SqlitePool,
    actor: &Actor<'_>,
    collection: &str,
    project_id: &str,
) -> Result<bool, IntelligenceError> {
    admin(actor)?;
    if owner_of(pool, collection).await?.as_deref() != Some(actor.project_id)
        || project_id == actor.project_id
    {
        return Err(IntelligenceError::PermissionDenied);
    }
    let done = sqlx::query(
        "DELETE FROM intelligence_shared_members WHERE collection = ? AND project_id = ?",
    )
    .bind(collection)
    .bind(project_id)
    .execute(pool)
    .await
    .map_err(storage)?;
    Ok(done.rows_affected() == 1)
}

/// Remove an item from a collection. Only the owning project may.
pub async fn unshare(
    pool: &SqlitePool,
    actor: &Actor<'_>,
    collection: &str,
    kind: &str,
    id: &str,
) -> Result<bool, IntelligenceError> {
    admin(actor)?;
    let done = sqlx::query("DELETE FROM intelligence_shared WHERE collection = ? AND item_kind = ? AND item_id = ? AND owner_project = ?")
        .bind(collection)
        .bind(kind)
        .bind(id)
        .bind(actor.project_id)
        .execute(pool)
        .await
        .map_err(storage)?;
    Ok(done.rows_affected() == 1)
}

fn item(row: &sqlx::sqlite::SqliteRow) -> SharedItem {
    SharedItem {
        collection: row.get("collection"),
        kind: row.get("item_kind"),
        id: row.get("item_id"),
        owner_project: row.get("owner_project"),
        body: serde_json::from_str(&row.get::<String, _>("item_json")).unwrap_or(Value::Null),
        shared_by: row.get("shared_by"),
        shared_at_ms: row.get("shared_at_ms"),
    }
}

/// Everything shared with `reader_project`, optionally of one kind. Reading
/// needs no admin permission, only membership, and the reader's own
/// configuration must allow cross-project access.
pub async fn discover(
    pool: &SqlitePool,
    reader_project: &str,
    cross_project_access: bool,
    kind: Option<&str>,
) -> Result<Vec<SharedItem>, IntelligenceError> {
    if !cross_project_access {
        return Err(IntelligenceError::PermissionDenied);
    }
    let rows = sqlx::query(
        "SELECT s.collection, s.item_kind, s.item_id, s.owner_project, s.item_json, s.shared_by, s.shared_at_ms
         FROM intelligence_shared s
         JOIN intelligence_shared_members m ON m.collection = s.collection AND m.project_id = ?
         WHERE (? IS NULL OR s.item_kind = ?)
         ORDER BY s.collection, s.item_kind, s.item_id",
    )
    .bind(reader_project)
    .bind(kind)
    .bind(kind)
    .fetch_all(pool)
    .await
    .map_err(storage)?;
    Ok(rows.iter().map(item).collect())
}

/// One collection, for a member. Anyone else is refused, and is not told
/// whether the collection exists.
pub async fn read(
    pool: &SqlitePool,
    reader_project: &str,
    cross_project_access: bool,
    collection: &str,
) -> Result<Vec<SharedItem>, IntelligenceError> {
    if !cross_project_access || !is_member(pool, collection, reader_project).await? {
        return Err(IntelligenceError::PermissionDenied);
    }
    Ok(discover(pool, reader_project, true, None)
        .await?
        .into_iter()
        .filter(|item| item.collection == collection)
        .collect())
}

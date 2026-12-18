//! Work tracker: typed, append-only snapshots and events of pull requests and
//! work items (Azure DevOps, GitHub), so an agent reads their state from the
//! local store instead of fetching it again every turn.
//!
//! It is built on the durable conversation store (`ax_durable_*`), with an
//! entity scope instead of a chat scope:
//!
//! - every entity (`pr:<repo>/<id>`, `wi:<project>/<id>`) owns one durable
//!   conversation (`trk_…`), listed in `ax_durable_entity` with its project,
//!   kind and freshness;
//! - its newest snapshot is the conversation's document `track_snapshot`;
//! - every change and every own action is one entry of kind `track` in that
//!   conversation, with the session and turn that wrote it.
//!
//! A put that changes no field stores no event (only the fetch time moves, so
//! a read can say how old the value is). Entity conversations are not chat
//! conversations: chat retention never prunes them, and `ax_durable read`
//! never shows them. Nothing goes into the vault, `ax_session` or the notes.
//!
//! Only ids, states, counts, names and timestamps are stored. Free text
//! (titles, names, notes) is refused when it looks like a secret, and a
//! snapshot has no field for comment text. The source system stays the
//! source of truth: a cached value is never the basis of a final verdict
//! (merge-ready, done) without a fresh fetch.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::{Row as _, SqlitePool};

/// Document kind of an entity's newest snapshot.
const SNAPSHOT_DOC: &str = "track_snapshot";
/// Entry kind of a tracker event.
pub const EVENT_KIND: &str = "track";
/// The most characters of one free-text value (title, name, note).
const TEXT_MAX: usize = 300;
/// Events `history` returns when the caller passes no limit.
const HISTORY_PAGE: i64 = 50;
/// Own actions an agent records with `event`.
pub const ACTION_TYPES: &[&str] = &[
    "review_request_sent",
    "reminder_sent",
    "thread_replied",
    "comment_posted",
    "pr_published",
    "commit_pushed",
    "vote_cast",
    "work_item_updated",
    "note",
];
/// File touched after every tracker write, so the live feed sends `tracker`.
pub const STAMP_FILE: &str = "tracker.stamp";

/// What an entity is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Pr,
    Wi,
}

impl EntityKind {
    pub fn prefix(self) -> &'static str {
        match self {
            EntityKind::Pr => "pr",
            EntityKind::Wi => "wi",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EntityKind::Pr => "pull request",
            EntityKind::Wi => "work item",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "pr" | "pull_request" | "pullrequest" => Some(EntityKind::Pr),
            "wi" | "work_item" | "workitem" => Some(EntityKind::Wi),
            _ => None,
        }
    }
}

/// `pr:<repo>/<id>` or `wi:<project>/<id>`; the scope may be left out on a
/// read (`pr:120876`) when one stored entity has that id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityKey {
    pub kind: EntityKind,
    /// Repository (PR) or project (work item); empty when not given.
    pub scope: String,
    pub id: String,
}

impl EntityKey {
    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = || {
            format!(
                "\"{text}\" is no tracker key: use pr:<repo>/<id> or wi:<project>/<id> (for example pr:website/120876, wi:Platform/1145699)"
            )
        };
        let (kind, rest) = text.trim().split_once(':').ok_or_else(bad)?;
        let kind = EntityKind::parse(kind).ok_or_else(bad)?;
        let rest = rest.trim().trim_start_matches('/');
        let (scope, id) = match rest.rsplit_once('/') {
            Some((scope, id)) => (scope.trim().to_string(), id.trim().to_string()),
            None => (String::new(), rest.to_string()),
        };
        let id = id.trim_start_matches('#').to_string();
        if id.is_empty()
            || id.len() > 64
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(bad());
        }
        if scope.len() > 200 || scope.chars().any(|c| c.is_control()) {
            return Err(bad());
        }
        Ok(Self { kind, scope, id })
    }

    pub fn text(&self) -> String {
        if self.scope.is_empty() {
            format!("{}:{}", self.kind.prefix(), self.id)
        } else {
            format!("{}:{}/{}", self.kind.prefix(), self.scope, self.id)
        }
    }
}

/// One reviewer of a pull request with their vote (Azure DevOps: 10 approved,
/// 5 approved with suggestions, 0 no vote, -5 waiting for author, -10 rejected;
/// GitHub reviews map to the same numbers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reviewer {
    pub name: String,
    #[serde(default)]
    pub vote: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
}

/// Comment thread counts of a pull request. Counts only: never comment text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Threads {
    #[serde(default)]
    pub active: i64,
    #[serde(default)]
    pub resolved: i64,
    /// Threads started by a person (not a bot or the system).
    #[serde(default)]
    pub human: i64,
}

/// The fields of a pull request snapshot. Every field is optional: a put
/// changes the fields it names and keeps the others.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrSnapshot {
    pub status: Option<String>,
    pub is_draft: Option<bool>,
    pub title: Option<String>,
    pub author: Option<String>,
    /// The person the tracker works for opened it.
    pub is_own: Option<bool>,
    pub source_branch: Option<String>,
    pub target_branch: Option<String>,
    pub last_source_commit: Option<String>,
    pub reviewers: Option<Vec<Reviewer>>,
    pub threads: Option<Threads>,
    pub work_items: Option<Vec<String>>,
    pub created_utc: Option<String>,
    /// The source system's last change (`lastUpdated` / `updated_at`).
    pub source_updated: Option<String>,
    pub url: Option<String>,
}

/// The fields of a work item snapshot.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WiSnapshot {
    pub state: Option<String>,
    pub title: Option<String>,
    pub work_item_type: Option<String>,
    pub assignee: Option<String>,
    pub parent: Option<String>,
    pub iteration: Option<String>,
    pub area: Option<String>,
    /// The source system's `changedDate`.
    pub changed_date: Option<String>,
    pub url: Option<String>,
}

/// Who wrote a change: the chat and its open turn.
#[derive(Debug, Clone, Default)]
pub struct Writer {
    pub session: Option<String>,
    pub turn: Option<String>,
    pub agent: Option<String>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn iso(ms: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

fn parse_time(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|t| t.timestamp_millis())
}

/// A free-text value: trimmed, one line, at most [`TEXT_MAX`] characters, and
/// refused when it reads like a secret.
fn clean_text(field: &str, text: &str) -> Result<String, String> {
    let one_line: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(TEXT_MAX)
        .collect();
    if ax_memory::redact_secrets(&one_line) != one_line {
        return Err(format!(
            "{field} looks like it holds a secret; the tracker stores ids, states, counts, names and timestamps only"
        ));
    }
    Ok(one_line)
}

fn clean_commit(text: &str) -> Result<String, String> {
    let t = text.trim().to_ascii_lowercase();
    if t.len() < 7 || t.len() > 64 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("lastSourceCommit \"{text}\" is no commit id"));
    }
    Ok(t)
}

fn clean_time(field: &str, text: &str) -> Result<String, String> {
    parse_time(text)
        .map(|_| text.trim().to_string())
        .ok_or_else(|| format!("{field} \"{text}\" is no RFC 3339 time"))
}

/// The snapshot as a flat object of the fields it names, checked.
fn snapshot_fields(kind: EntityKind, raw: &Value) -> Result<Map<String, Value>, String> {
    let named = |e: serde_json::Error| {
        let allowed = match kind {
            EntityKind::Pr => "status, isDraft, title, author, isOwn, sourceBranch, targetBranch, lastSourceCommit, reviewers [{name, vote, required}], threads {active, resolved, human}, workItems, createdUtc, sourceUpdated, url",
            EntityKind::Wi => "state, title, workItemType, assignee, parent, iteration, area, changedDate, url",
        };
        format!(
            "snapshot of a {}: {e}. Fields: {allowed}. Never comment text.",
            kind.label()
        )
    };
    let mut value = match kind {
        EntityKind::Pr => {
            let mut s: PrSnapshot = serde_json::from_value(raw.clone()).map_err(named)?;
            for (field, v) in [
                ("title", &mut s.title),
                ("author", &mut s.author),
                ("status", &mut s.status),
                ("sourceBranch", &mut s.source_branch),
                ("targetBranch", &mut s.target_branch),
                ("url", &mut s.url),
            ] {
                if let Some(t) = v.as_mut() {
                    *t = clean_text(field, t)?;
                }
            }
            if let Some(c) = s.last_source_commit.as_mut() {
                *c = clean_commit(c)?;
            }
            for (field, v) in [
                ("createdUtc", &mut s.created_utc),
                ("sourceUpdated", &mut s.source_updated),
            ] {
                if let Some(t) = v.as_mut() {
                    *t = clean_time(field, t)?;
                }
            }
            if let Some(reviewers) = s.reviewers.as_mut() {
                for r in reviewers.iter_mut() {
                    r.name = clean_text("reviewer name", &r.name)?;
                }
                reviewers.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
                reviewers.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
            }
            if let Some(items) = s.work_items.as_mut() {
                for i in items.iter_mut() {
                    *i = clean_text("workItems", i)?;
                }
                items.sort();
                items.dedup();
            }
            serde_json::to_value(s).map_err(|e| e.to_string())?
        }
        EntityKind::Wi => {
            let mut s: WiSnapshot = serde_json::from_value(raw.clone()).map_err(named)?;
            for (field, v) in [
                ("state", &mut s.state),
                ("title", &mut s.title),
                ("workItemType", &mut s.work_item_type),
                ("assignee", &mut s.assignee),
                ("parent", &mut s.parent),
                ("iteration", &mut s.iteration),
                ("area", &mut s.area),
                ("url", &mut s.url),
            ] {
                if let Some(t) = v.as_mut() {
                    *t = clean_text(field, t)?;
                }
            }
            if let Some(t) = s.changed_date.as_mut() {
                *t = clean_time("changedDate", t)?;
            }
            serde_json::to_value(s).map_err(|e| e.to_string())?
        }
    };
    let obj = value.as_object_mut().ok_or("a snapshot is an object")?;
    obj.retain(|_, v| !v.is_null());
    Ok(std::mem::take(obj))
}

/// The events a change of `field` from `old` to `new` makes.
fn field_events(field: &str, old: Option<&Value>, new: &Value) -> Vec<Value> {
    let ev = |kind: &str, extra: Value| {
        let mut e = json!({ "type": kind, "field": field, "from": old.cloned(), "to": new });
        if let (Some(e), Some(extra)) = (e.as_object_mut(), extra.as_object()) {
            for (k, v) in extra {
                e.insert(k.clone(), v.clone());
            }
        }
        e
    };
    match field {
        "isDraft" => match (old.and_then(Value::as_bool), new.as_bool()) {
            (Some(true), Some(false)) => vec![ev("published", json!({}))],
            (Some(false), Some(true)) => vec![ev("set_to_draft", json!({}))],
            _ => vec![ev("field_changed", json!({}))],
        },
        "status" => {
            let to = new.as_str().unwrap_or("").to_ascii_lowercase();
            let kind = match to.as_str() {
                "completed" | "merged" => "completed",
                "abandoned" | "closed" => "abandoned",
                _ => "status_changed",
            };
            vec![ev(kind, json!({}))]
        }
        "state" => vec![ev("state_changed", json!({}))],
        "assignee" => vec![ev("assigned", json!({}))],
        "lastSourceCommit" => vec![ev("pushed", json!({}))],
        "reviewers" => reviewer_events(old, new),
        "threads" => {
            let count = |v: Option<&Value>, k: &str| {
                v.and_then(|v| v.get(k))
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
            };
            let more_human = count(Some(new), "human") > count(old, "human");
            let more_active = count(Some(new), "active") > count(old, "active");
            let kind = if more_human || more_active {
                "comment_added"
            } else if count(Some(new), "resolved") > count(old, "resolved") {
                "thread_resolved"
            } else {
                "threads_changed"
            };
            vec![ev(kind, json!({}))]
        }
        _ => vec![ev("field_changed", json!({}))],
    }
}

fn reviewer_events(old: Option<&Value>, new: &Value) -> Vec<Value> {
    let map = |v: Option<&Value>| -> BTreeMap<String, (String, i64)> {
        v.and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|r| {
                        let name = r.get("name")?.as_str()?.to_string();
                        let vote = r.get("vote").and_then(Value::as_i64).unwrap_or(0);
                        Some((name.to_lowercase(), (name, vote)))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let (before, after) = (map(old), map(Some(new)));
    let mut out = Vec::new();
    for (key, (name, vote)) in &after {
        match before.get(key) {
            None => out.push(json!({ "type": "reviewer_added", "field": "reviewers", "reviewer": name, "to": vote })),
            Some((_, old_vote)) if old_vote != vote => out.push(json!({
                "type": "vote_changed", "field": "reviewers", "reviewer": name, "from": old_vote, "to": vote
            })),
            _ => {}
        }
    }
    for (key, (name, vote)) in &before {
        if !after.contains_key(key) {
            out.push(json!({ "type": "reviewer_removed", "field": "reviewers", "reviewer": name, "from": vote }));
        }
    }
    out
}

fn conversation_id(project: &str, key: &str) -> String {
    let digest = Sha256::digest(format!("{project}\0{key}").as_bytes());
    let hex: String = digest.iter().take(12).map(|b| format!("{b:02x}")).collect();
    format!("trk_{hex}")
}

/// One stored entity.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entity {
    pub key: String,
    pub kind: EntityKind,
    pub fields: Map<String, Value>,
    /// When the caller fetched the newest snapshot from the source (ms).
    pub fetched_ms: i64,
    pub fetched_utc: String,
    /// The source system's own last change, when the snapshot named it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_updated: Option<String>,
    /// Seconds since `fetched_ms`.
    pub age_seconds: i64,
    pub events: i64,
    #[serde(skip)]
    conversation: String,
}

async fn entity_row(pool: &SqlitePool, project: &str, key: &str) -> Result<Option<Entity>, String> {
    let row = sqlx::query(
        "SELECT e.key, e.kind, e.conversation, e.fetched_ms, e.source_updated, e.events, d.body
         FROM ax_durable_entity e
         LEFT JOIN ax_durable_document d ON d.conversation_id = e.conversation AND d.kind = ?3
         WHERE e.project = ?1 AND e.key = ?2",
    )
    .bind(project)
    .bind(key)
    .bind(SNAPSHOT_DOC)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(row.map(|r| to_entity(&r)))
}

fn to_entity(r: &sqlx::sqlite::SqliteRow) -> Entity {
    let kind = r
        .try_get::<String, _>(1)
        .ok()
        .and_then(|k| EntityKind::parse(&k))
        .unwrap_or(EntityKind::Pr);
    let fetched_ms: i64 = r.try_get(3).unwrap_or(0);
    let fields = r
        .try_get::<Option<String>, _>(6)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_str::<Value>(&b).ok())
        .and_then(|v| v.get("fields").and_then(Value::as_object).cloned())
        .unwrap_or_default();
    Entity {
        key: r.try_get(0).unwrap_or_default(),
        kind,
        conversation: r.try_get(2).unwrap_or_default(),
        fetched_ms,
        fetched_utc: iso(fetched_ms),
        source_updated: r.try_get::<Option<String>, _>(4).ok().flatten(),
        age_seconds: ((now_ms() - fetched_ms) / 1000).max(0),
        events: r.try_get(5).unwrap_or(0),
        fields,
    }
}

/// The stored key a read names: the key itself, or the one entity with that
/// kind and id when the scope was left out.
async fn resolve(
    pool: &SqlitePool,
    project: &str,
    key: &EntityKey,
) -> Result<Option<String>, String> {
    let text = key.text();
    let exact: Option<String> =
        sqlx::query_scalar("SELECT key FROM ax_durable_entity WHERE project = ? AND key = ?")
            .bind(project)
            .bind(&text)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    if exact.is_some() || !key.scope.is_empty() {
        return Ok(exact);
    }
    let like = format!("{}:%/{}", key.kind.prefix(), key.id);
    let found: Vec<String> = sqlx::query_scalar(
        "SELECT key FROM ax_durable_entity WHERE project = ? AND key LIKE ? ORDER BY key",
    )
    .bind(project)
    .bind(like)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    match found.len() {
        0 => Ok(None),
        1 => Ok(found.into_iter().next()),
        _ => Err(format!(
            "{} matches more than one entity: {}; name the scope",
            text,
            found.join(", ")
        )),
    }
}

async fn append_event(
    pool: &SqlitePool,
    conversation: &str,
    key: &str,
    mut event: Value,
    at_ms: i64,
    writer: &Writer,
) -> Result<i64, String> {
    if let Some(e) = event.as_object_mut() {
        e.insert("key".into(), json!(key));
        e.insert("at".into(), json!(iso(at_ms)));
        e.insert("atMs".into(), json!(at_ms));
        if let Some(s) = &writer.session {
            e.insert("session".into(), json!(s));
        }
        if let Some(t) = &writer.turn {
            e.insert("turn".into(), json!(t));
        }
        if let Some(a) = &writer.agent {
            e.insert("agent".into(), json!(a));
        }
    }
    // A tracker event is an entry of the entity's durable conversation; its
    // kind is not one `ax_durable append` takes, so chats never write one.
    let id = sqlx::query(
        "INSERT INTO ax_durable_entry (conversation_id, kind, body, head, created_at)
         VALUES (?, ?, ?, NULL, ?)",
    )
    .bind(conversation)
    .bind(EVENT_KIND)
    .bind(event.to_string())
    .bind(at_ms.div_euclid(1000))
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?
    .last_insert_rowid();
    sqlx::query("UPDATE ax_durable_entity SET events = events + 1 WHERE conversation = ?")
        .bind(conversation)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(id)
}

async fn ensure_entity(
    pool: &SqlitePool,
    project: &str,
    key: &EntityKey,
) -> Result<(String, bool), String> {
    let text = key.text();
    let conversation = conversation_id(project, &text);
    let now = now_ms();
    sqlx::query(
        "INSERT OR IGNORE INTO ax_durable_conversation (id, parent_id, fork_entry, created_at)
         VALUES (?, NULL, NULL, ?)",
    )
    .bind(&conversation)
    .bind(now / 1000)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    let added = sqlx::query(
        "INSERT OR IGNORE INTO ax_durable_entity
           (project, key, kind, conversation, fetched_ms, source_updated, updated_ms, events)
         VALUES (?, ?, ?, ?, 0, NULL, ?, 0)",
    )
    .bind(project)
    .bind(&text)
    .bind(key.kind.prefix())
    .bind(&conversation)
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?
    .rows_affected()
        > 0;
    Ok((conversation, added))
}

/// What a put did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PutResult {
    pub key: String,
    pub created: bool,
    /// The events the put stored; empty when nothing changed.
    pub events: Vec<Value>,
    pub fetched_utc: String,
}

/// Stores a snapshot. Named fields replace the stored ones; a field that does
/// not change stores nothing. `fetched` is when the caller read the source
/// (default now).
pub async fn put(
    pool: &SqlitePool,
    root: &Path,
    key: &EntityKey,
    snapshot: &Value,
    fetched: Option<&str>,
    writer: &Writer,
) -> Result<PutResult, String> {
    if key.scope.is_empty() {
        return Err(format!(
            "put needs the full key: {}:<{}>/{}",
            key.kind.prefix(),
            if key.kind == EntityKind::Pr {
                "repo"
            } else {
                "project"
            },
            key.id
        ));
    }
    let project = crate::context_cache::project_scope(root);
    let fields = snapshot_fields(key.kind, snapshot)?;
    let fetched_ms = match fetched.filter(|f| !f.trim().is_empty()) {
        Some(f) => {
            parse_time(f).ok_or_else(|| format!("fetchedUtc \"{f}\" is no RFC 3339 time"))?
        }
        None => now_ms(),
    };
    let text = key.text();
    let (conversation, created) = ensure_entity(pool, &project, key).await?;
    let old = entity_row(pool, &project, &text)
        .await?
        .map(|e| e.fields)
        .unwrap_or_default();
    let mut merged = old.clone();
    let mut events = Vec::new();
    for (field, value) in &fields {
        let before = old.get(field);
        if before == Some(value) {
            continue;
        }
        merged.insert(field.clone(), value.clone());
        // The first snapshot is the start of the history, not a change.
        if !created {
            events.extend(field_events(field, before, value));
        }
    }
    if created {
        events.push(json!({ "type": "tracked", "fields": fields.keys().collect::<Vec<_>>() }));
    }
    let source_updated = merged
        .get("sourceUpdated")
        .or_else(|| merged.get("changedDate"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    if merged != old || created {
        let body = json!({ "key": text, "kind": key.kind.prefix(), "fields": merged });
        sqlx::query(
            "INSERT INTO ax_durable_document (conversation_id, kind, body, updated_at)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(conversation_id, kind) DO UPDATE SET body = excluded.body, updated_at = excluded.updated_at",
        )
        .bind(&conversation)
        .bind(SNAPSHOT_DOC)
        .bind(body.to_string())
        .bind(fetched_ms / 1000)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    sqlx::query(
        "UPDATE ax_durable_entity SET fetched_ms = MAX(fetched_ms, ?), source_updated = ?, updated_ms = ?
         WHERE project = ? AND key = ?",
    )
    .bind(fetched_ms)
    .bind(&source_updated)
    .bind(now_ms())
    .bind(&project)
    .bind(&text)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    let mut stored = Vec::new();
    for event in events {
        append_event(
            pool,
            &conversation,
            &text,
            event.clone(),
            fetched_ms,
            writer,
        )
        .await?;
        stored.push(event);
    }
    touch_stamp(root);
    Ok(PutResult {
        key: text,
        created,
        events: stored,
        fetched_utc: iso(fetched_ms),
    })
}

/// Records an own action (review request sent, reminder, reply, publish,
/// push). `data` holds its ids: channel, postId, threadId, commit, vote, url,
/// note, at.
pub async fn record_action(
    pool: &SqlitePool,
    root: &Path,
    key: &EntityKey,
    action: &str,
    data: &Value,
    writer: &Writer,
) -> Result<Value, String> {
    let action = action.trim().to_ascii_lowercase().replace('-', "_");
    if !ACTION_TYPES.contains(&action.as_str()) {
        return Err(format!(
            "unknown event type \"{action}\"; use one of {}",
            ACTION_TYPES.join(", ")
        ));
    }
    let project = crate::context_cache::project_scope(root);
    let stored = resolve(pool, &project, key).await?;
    let key = match stored {
        Some(text) => EntityKey::parse(&text)?,
        None if key.scope.is_empty() => {
            return Err(format!(
                "{} is not tracked yet; name the full key ({}:<scope>/{})",
                key.text(),
                key.kind.prefix(),
                key.id
            ))
        }
        None => key.clone(),
    };
    let mut event = json!({ "type": action, "source": "action" });
    let allowed = [
        "channel", "postId", "threadId", "commit", "vote", "url", "note", "reviewer",
    ];
    if let Some(obj) = data.as_object() {
        for (k, v) in obj {
            if matches!(k.as_str(), "at" | "type" | "key") {
                continue;
            }
            if !allowed.contains(&k.as_str()) {
                return Err(format!(
                    "event field \"{k}\" is not stored; use {}",
                    allowed.join(", ")
                ));
            }
            let value = match (k.as_str(), v) {
                ("vote", Value::Number(n)) => json!(n),
                ("commit", Value::String(s)) => json!(clean_commit(s)?),
                (_, Value::String(s)) => json!(clean_text(k, s)?),
                (_, Value::Number(n)) => json!(n.to_string()),
                _ => return Err(format!("event field \"{k}\" takes a string")),
            };
            event[k.as_str()] = value;
        }
    }
    let at_ms = match data.get("at").and_then(Value::as_str) {
        Some(at) => parse_time(at).ok_or_else(|| format!("at \"{at}\" is no RFC 3339 time"))?,
        None => now_ms(),
    };
    let (conversation, _) = ensure_entity(pool, &project, &key).await?;
    let text = key.text();
    append_event(pool, &conversation, &text, event.clone(), at_ms, writer).await?;
    touch_stamp(root);
    event["key"] = json!(text);
    event["at"] = json!(iso(at_ms));
    Ok(event)
}

/// One entity with its age. `Ok(None)` when it is not tracked.
pub async fn get(
    pool: &SqlitePool,
    root: &Path,
    key: &EntityKey,
) -> Result<Option<Entity>, String> {
    let project = crate::context_cache::project_scope(root);
    let Some(text) = resolve(pool, &project, key).await? else {
        return Ok(None);
    };
    entity_row(pool, &project, &text).await
}

/// One stored event.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackEvent {
    pub entry: i64,
    pub at_ms: i64,
    pub event: Value,
}

fn to_event(id: i64, body: &str, created_secs: i64) -> TrackEvent {
    let event: Value = serde_json::from_str(body).unwrap_or_else(|_| json!({ "raw": body }));
    let at_ms = event
        .get("atMs")
        .and_then(Value::as_i64)
        .unwrap_or(created_secs * 1000);
    TrackEvent {
        entry: id,
        at_ms,
        event,
    }
}

/// The events of one entity, newest first. `types` keeps only those types.
pub async fn history(
    pool: &SqlitePool,
    root: &Path,
    key: &EntityKey,
    types: &[String],
    limit: Option<i64>,
) -> Result<Option<(String, Vec<TrackEvent>)>, String> {
    let project = crate::context_cache::project_scope(root);
    let Some(text) = resolve(pool, &project, key).await? else {
        return Ok(None);
    };
    let conversation = conversation_id(&project, &text);
    let rows = sqlx::query(
        "SELECT id, body, created_at FROM ax_durable_entry
         WHERE conversation_id = ? AND kind = ? ORDER BY id DESC",
    )
    .bind(&conversation)
    .bind(EVENT_KIND)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let limit = limit.unwrap_or(HISTORY_PAGE).clamp(1, 1000) as usize;
    let mut out: Vec<TrackEvent> = rows
        .iter()
        .map(|r| {
            to_event(
                r.try_get(0).unwrap_or(0),
                &r.try_get::<String, _>(1).unwrap_or_default(),
                r.try_get(2).unwrap_or(0),
            )
        })
        .filter(|e| {
            types.is_empty()
                || e.event
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| types.iter().any(|w| w == t))
        })
        .collect();
    out.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then(b.entry.cmp(&a.entry)));
    out.truncate(limit);
    Ok(Some((text, out)))
}

/// The events of every entity of the project between `since` and `until`
/// (ms), newest first: the tracker's part of `ax_history`.
pub async fn events_between(
    pool: &SqlitePool,
    root: &Path,
    since_ms: i64,
    until_ms: i64,
    limit: i64,
) -> Result<Vec<TrackEvent>, String> {
    let project = crate::context_cache::project_scope(root);
    let rows = sqlx::query(
        "SELECT d.id, d.body, d.created_at FROM ax_durable_entry d
         JOIN ax_durable_entity e ON e.conversation = d.conversation_id
         WHERE e.project = ?1 AND d.kind = ?2 AND d.created_at >= ?3 AND d.created_at <= ?4
         ORDER BY d.created_at DESC, d.id DESC LIMIT ?5",
    )
    .bind(&project)
    .bind(EVENT_KIND)
    .bind(since_ms.div_euclid(1000))
    .bind(until_ms.div_euclid(1000))
    .bind(limit.clamp(1, 2000))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .map(|r| {
            to_event(
                r.try_get(0).unwrap_or(0),
                &r.try_get::<String, _>(1).unwrap_or_default(),
                r.try_get(2).unwrap_or(0),
            )
        })
        .collect())
}

/// A filter over the stored entities.
#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    pub kind: Option<EntityKind>,
    /// Snapshot status (PR) or state (work item), case-insensitive.
    pub status: Option<String>,
    pub own: Option<bool>,
    /// PRs that are open, not draft, without an approving vote, and waiting
    /// at least this many office hours since they were published.
    pub waiting_office_hours: Option<f64>,
    /// Entities fetched longer ago than this many minutes.
    pub older_than_min: Option<i64>,
    pub limit: Option<i64>,
}

/// An entity of a list, with how long it waits for review when asked.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    #[serde(flatten)]
    pub entity: Entity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_office_hours: Option<f64>,
}

/// Office hours (Monday to Friday, 09:00 to 17:00 local time) between two moments.
pub fn office_hours_between(from_ms: i64, to_ms: i64) -> f64 {
    use chrono::{Datelike, Local, TimeZone};
    if to_ms <= from_ms {
        return 0.0;
    }
    let (Some(from), Some(to)) = (
        Local.timestamp_millis_opt(from_ms).single(),
        Local.timestamp_millis_opt(to_ms).single(),
    ) else {
        return 0.0;
    };
    let mut total = 0.0;
    let mut day = from.date_naive();
    let last = to.date_naive();
    while day <= last {
        let weekday = day.weekday().number_from_monday();
        if weekday <= 5 {
            let open = day.and_hms_opt(9, 0, 0);
            let close = day.and_hms_opt(17, 0, 0);
            if let (Some(open), Some(close)) = (open, close) {
                let open = Local.from_local_datetime(&open).earliest();
                let close = Local.from_local_datetime(&close).earliest();
                if let (Some(open), Some(close)) = (open, close) {
                    let start = open.max(from);
                    let end = close.min(to);
                    if end > start {
                        total += (end - start).num_seconds() as f64 / 3600.0;
                    }
                }
            }
        }
        match day.succ_opt() {
            Some(next) => day = next,
            None => break,
        }
    }
    (total * 100.0).round() / 100.0
}

fn approved(fields: &Map<String, Value>) -> bool {
    fields
        .get("reviewers")
        .and_then(Value::as_array)
        .is_some_and(|rs| {
            rs.iter()
                .any(|r| r.get("vote").and_then(Value::as_i64).unwrap_or(0) >= 5)
        })
}

/// When a PR started waiting for review: its last `published` event, else
/// when it was created, else when it was first tracked.
async fn waiting_since(pool: &SqlitePool, e: &Entity) -> Option<i64> {
    let published: Option<String> = sqlx::query_scalar(
        "SELECT body FROM ax_durable_entry WHERE conversation_id = ? AND kind = ?
           AND body LIKE '%\"type\":\"published\"%' ORDER BY id DESC LIMIT 1",
    )
    .bind(&e.conversation)
    .bind(EVENT_KIND)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    if let Some(at) = published
        .and_then(|b| serde_json::from_str::<Value>(&b).ok())
        .and_then(|v| v.get("atMs").and_then(Value::as_i64))
    {
        return Some(at);
    }
    if let Some(at) = e
        .fields
        .get("createdUtc")
        .and_then(Value::as_str)
        .and_then(parse_time)
    {
        return Some(at);
    }
    sqlx::query_scalar::<_, i64>(
        "SELECT MIN(created_at) * 1000 FROM ax_durable_entry WHERE conversation_id = ?",
    )
    .bind(&e.conversation)
    .fetch_one(pool)
    .await
    .ok()
}

/// The stored entities that match `q`, most recently fetched first.
pub async fn list(pool: &SqlitePool, root: &Path, q: &ListQuery) -> Result<Vec<Listed>, String> {
    let project = crate::context_cache::project_scope(root);
    let rows = sqlx::query(
        "SELECT e.key, e.kind, e.conversation, e.fetched_ms, e.source_updated, e.events, d.body
         FROM ax_durable_entity e
         LEFT JOIN ax_durable_document d ON d.conversation_id = e.conversation AND d.kind = ?2
         WHERE e.project = ?1 AND (?3 IS NULL OR e.kind = ?3)
         ORDER BY e.fetched_ms DESC, e.key",
    )
    .bind(&project)
    .bind(SNAPSHOT_DOC)
    .bind(q.kind.map(EntityKind::prefix))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let now = now_ms();
    let mut out = Vec::new();
    for row in &rows {
        let e = to_entity(row);
        let field = |k: &str| e.fields.get(k).and_then(Value::as_str).unwrap_or("");
        if let Some(want) = &q.status {
            let have = if e.kind == EntityKind::Pr {
                field("status")
            } else {
                field("state")
            };
            if !have.eq_ignore_ascii_case(want.trim()) {
                continue;
            }
        }
        if let Some(own) = q.own {
            if e.fields
                .get("isOwn")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                != own
            {
                continue;
            }
        }
        if let Some(min) = q.older_than_min {
            if e.age_seconds < min * 60 {
                continue;
            }
        }
        let status = field("status").to_ascii_lowercase();
        let mut listed = Listed {
            entity: e,
            waiting_since: None,
            waiting_office_hours: None,
        };
        if let Some(hours) = q.waiting_office_hours {
            let e = &listed.entity;
            let open =
                e.kind == EntityKind::Pr && matches!(status.as_str(), "active" | "open" | "");
            let draft = e
                .fields
                .get("isDraft")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !open || draft || approved(&e.fields) {
                continue;
            }
            let Some(since) = waiting_since(pool, e).await else {
                continue;
            };
            let waited = office_hours_between(since, now);
            if waited < hours {
                continue;
            }
            listed.waiting_since = Some(iso(since));
            listed.waiting_office_hours = Some(waited);
        }
        out.push(listed);
        if q.limit.is_some_and(|l| out.len() as i64 >= l) {
            break;
        }
    }
    Ok(out)
}

/// The one-line preflight pointer for the tracked entities a prompt names
/// (`pr:…`, `wi:…`, or `PR 120876` / `#120876` / `work item 1145699`), at most
/// three. `None` when the prompt names none.
pub async fn pointer_for_prompt(pool: &SqlitePool, root: &Path, prompt: &str) -> Option<String> {
    let ids = mentioned_ids(prompt);
    if ids.is_empty() {
        return None;
    }
    let project = crate::context_cache::project_scope(root);
    let mut found: Vec<(String, i64)> = Vec::new();
    for id in ids.iter().take(8) {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT key, fetched_ms FROM ax_durable_entity
             WHERE project = ? AND (key LIKE ? OR key LIKE ? OR key = ?) LIMIT 3",
        )
        .bind(&project)
        .bind(format!("%/{id}"))
        .bind(format!("%:{id}"))
        .bind(id)
        .fetch_all(pool)
        .await
        .ok()?;
        for row in rows {
            if !found.iter().any(|(k, _)| *k == row.0) {
                found.push(row);
            }
        }
    }
    if found.is_empty() {
        return None;
    }
    let now = now_ms();
    let parts: Vec<String> = found
        .iter()
        .take(3)
        .map(|(key, at)| format!("{key} cached {} ago", age_words((now - at) / 1000)))
        .collect();
    Some(format!(
        "Tracked: {} (ax_track get <key>; fetch fresh before a final verdict or a write)",
        parts.join(", ")
    ))
}

/// [`pointer_for_prompt`] on the project's store; opens it only when the
/// prompt names an id.
pub async fn pointer(root: &Path, prompt: &str) -> Option<String> {
    if mentioned_ids(prompt).is_empty() {
        return None;
    }
    let pool = crate::project_store::open_project_pool(root).await.ok()?;
    pointer_for_prompt(&pool, root, prompt).await
}

/// The ids a prompt names: whole tracker keys and numbers after PR, pull
/// request, work item, WI or `#`.
fn mentioned_ids(prompt: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |id: &str| {
        let id = id.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if !id.is_empty() && !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
    };
    let words: Vec<&str> = prompt.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        let lower = w.to_ascii_lowercase();
        if let Ok(key) =
            EntityKey::parse(w.trim_matches(|c: char| matches!(c, ',' | '.' | ')' | '(' | '`')))
        {
            push(&key.id);
            continue;
        }
        let number = |s: &str| {
            let t = s.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            (t.len() >= 3 && t.chars().all(|c| c.is_ascii_digit())).then(|| t.to_string())
        };
        if let Some(rest) = lower.strip_prefix('#').or_else(|| lower.strip_prefix('!')) {
            if let Some(n) = number(rest) {
                push(&n);
            }
            continue;
        }
        let next = words.get(i + 1).copied().unwrap_or("");
        let after_item = lower == "item" && i > 0 && words[i - 1].eq_ignore_ascii_case("work");
        if matches!(lower.as_str(), "pr" | "wi" | "dia") || after_item || lower == "request" {
            if let Some(n) = number(next) {
                push(&n);
            }
        }
    }
    out
}

fn age_words(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 90 {
        format!("{secs} s")
    } else if secs < 90 * 60 {
        format!("{} min", secs / 60)
    } else if secs < 48 * 3600 {
        format!("{} h", secs / 3600)
    } else {
        format!("{} d", secs / 86_400)
    }
}

/// Marks a tracker write for the live feed (`.ax/tracker.stamp`).
fn touch_stamp(root: &Path) {
    if let Some(ax) = crate::project_store::project_ax_dir(root) {
        let _ = std::fs::write(ax.join(STAMP_FILE), now_ms().to_string());
    }
}

/// The open turn of `session` (its newest turn without an end), if any.
pub async fn open_turn(pool: &SqlitePool, session: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT t.turn_id FROM ax_session_turn t
         WHERE (t.session_id = ?1 OR t.session_id IN
                (SELECT s.session_id FROM ax_session s WHERE s.external_chat_id = ?1))
         ORDER BY t.ended_at_ms IS NOT NULL, t.started_at_ms DESC LIMIT 1",
    )
    .bind(session)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
}

// ------------------------------------------------------------------ text

fn entity_line(e: &Entity) -> String {
    let f = |k: &str| e.fields.get(k).and_then(Value::as_str).unwrap_or("");
    let state = match e.kind {
        EntityKind::Pr => {
            let draft = e.fields.get("isDraft").and_then(Value::as_bool) == Some(true);
            format!("{}{}", f("status"), if draft { " (draft)" } else { "" })
        }
        EntityKind::Wi => f("state").to_string(),
    };
    format!(
        "{} [{}] {} (fetched {} ago)",
        e.key,
        if state.trim().is_empty() {
            "?"
        } else {
            state.trim()
        },
        f("title"),
        age_words(e.age_seconds)
    )
}

/// What an event says, in one line.
pub fn event_line(e: &TrackEvent) -> String {
    let v = &e.event;
    let s = |k: &str| match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    let kind = s("type");
    let what = match kind.as_str() {
        "vote_changed" => format!("vote of {} {} -> {}", s("reviewer"), s("from"), s("to")),
        "reviewer_added" => format!("reviewer added: {} (vote {})", s("reviewer"), s("to")),
        "reviewer_removed" => format!("reviewer removed: {}", s("reviewer")),
        "tracked" => "first snapshot".to_string(),
        k if ACTION_TYPES.contains(&k) => {
            let mut parts = vec![k.replace('_', " ")];
            for key in ["channel", "postId", "threadId", "commit", "vote", "note"] {
                let val = s(key);
                if !val.is_empty() {
                    parts.push(format!("{key}={val}"));
                }
            }
            parts.join(" ")
        }
        _ => {
            let from = s("from");
            let to = s("to");
            if from.is_empty() {
                format!("{} {}: {}", kind.replace('_', " "), s("field"), to)
            } else {
                format!(
                    "{} {}: {} -> {}",
                    kind.replace('_', " "),
                    s("field"),
                    from,
                    to
                )
            }
        }
    };
    let by = match (
        v.get("session").and_then(Value::as_str),
        v.get("turn").and_then(Value::as_str),
    ) {
        (Some(sess), Some(turn)) => format!(" (chat {sess}, turn {turn})"),
        (Some(sess), None) => format!(" (chat {sess})"),
        _ => String::new(),
    };
    format!("{} {} {}{}", s("at"), s("key"), what, by)
}

// ------------------------------------------------------------- tool entry

fn text_arg(params: &Value, key: &str) -> Option<String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Actions of `ax_track` that change the store.
pub const WRITE_ACTIONS: &[&str] = &["put", "event"];

/// `ax_track` / `ax track`: get, history, list, put, event.
pub async fn track_call(root: &Path, params: &Value, writer: Writer) -> Result<Value, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    track_call_in(&pool, root, params, writer).await
}

pub async fn track_call_in(
    pool: &SqlitePool,
    root: &Path,
    params: &Value,
    mut writer: Writer,
) -> Result<Value, String> {
    let action = text_arg(params, "action").unwrap_or_else(|| "list".into());
    let key = || -> Result<EntityKey, String> {
        EntityKey::parse(
            &text_arg(params, "key").ok_or("give key: pr:<repo>/<id> or wi:<project>/<id>")?,
        )
    };
    if writer.turn.is_none() {
        if let Some(session) = writer.session.clone() {
            writer.turn = open_turn(pool, &session).await;
        }
    }
    match action.as_str() {
        "get" => {
            let key = key()?;
            let max_age = params.get("maxAgeMin").and_then(Value::as_i64);
            match get(pool, root, &key).await? {
                None => Ok(json!({
                    "text": format!("{} is not tracked. Fetch it from the source and store it with ax_track put.", key.text()),
                    "found": false,
                })),
                Some(e) => {
                    let stale = max_age.map(|m| e.age_seconds > m * 60);
                    let last_actions = history(
                        pool,
                        root,
                        &key,
                        &ACTION_TYPES
                            .iter()
                            .map(|s| s.to_string())
                            .collect::<Vec<_>>(),
                        Some(5),
                    )
                    .await?
                    .map(|(_, ev)| ev)
                    .unwrap_or_default();
                    let mut text = entity_line(&e);
                    text.push('\n');
                    text.push_str(&serde_json::to_string_pretty(&e.fields).unwrap_or_default());
                    if stale == Some(true) {
                        text.push_str(&format!(
                            "\nStale: older than {} min; fetch it again.",
                            max_age.unwrap_or(0)
                        ));
                    }
                    if !last_actions.is_empty() {
                        text.push_str("\nOwn actions:");
                        for a in &last_actions {
                            text.push_str(&format!("\n- {}", event_line(a)));
                        }
                    }
                    Ok(json!({
                        "text": text,
                        "found": true,
                        "entity": e,
                        "stale": stale,
                        "lastActions": last_actions,
                    }))
                }
            }
        }
        "history" => {
            let key = key()?;
            let types: Vec<String> = match params.get("types") {
                Some(Value::Array(a)) => a
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect(),
                Some(Value::String(s)) => s
                    .split(',')
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                    .collect(),
                _ => Vec::new(),
            };
            let limit = params.get("limit").and_then(Value::as_i64);
            match history(pool, root, &key, &types, limit).await? {
                None => Ok(
                    json!({ "text": format!("{} is not tracked.", key.text()), "found": false, "events": [] }),
                ),
                Some((text_key, events)) => {
                    let lines: Vec<String> = events.iter().map(event_line).collect();
                    Ok(json!({
                        "text": if lines.is_empty() { format!("No events of {text_key}.") } else { lines.join("\n") },
                        "found": true,
                        "key": text_key,
                        "events": events,
                    }))
                }
            }
        }
        "list" => {
            let q = ListQuery {
                kind: text_arg(params, "kind").and_then(|k| EntityKind::parse(&k)),
                status: text_arg(params, "status"),
                own: params.get("own").and_then(Value::as_bool),
                waiting_office_hours: params.get("waitingOfficeHours").and_then(Value::as_f64),
                older_than_min: params.get("olderThanMin").and_then(Value::as_i64),
                limit: params.get("limit").and_then(Value::as_i64),
            };
            let rows = list(pool, root, &q).await?;
            let lines: Vec<String> = rows
                .iter()
                .map(|l| match l.waiting_office_hours {
                    Some(h) => format!("{}; waiting {h} office hours", entity_line(&l.entity)),
                    None => entity_line(&l.entity),
                })
                .collect();
            Ok(json!({
                "text": if lines.is_empty() { "No tracked entities match.".to_string() } else { lines.join("\n") },
                "total": rows.len(),
                "entities": rows,
            }))
        }
        "put" => {
            let key = key()?;
            let snapshot = params
                .get("snapshot")
                .cloned()
                .ok_or("put needs snapshot: the fields of the entity")?;
            let fetched = text_arg(params, "fetchedUtc");
            let done = put(pool, root, &key, &snapshot, fetched.as_deref(), &writer).await?;
            let text = if done.created {
                format!("Tracking {} (first snapshot).", done.key)
            } else if done.events.is_empty() {
                format!("{} unchanged; fetch time updated.", done.key)
            } else {
                let kinds: Vec<&str> = done
                    .events
                    .iter()
                    .filter_map(|e| e.get("type").and_then(Value::as_str))
                    .collect();
                format!(
                    "{}: {} event(s): {}.",
                    done.key,
                    done.events.len(),
                    kinds.join(", ")
                )
            };
            Ok(json!({ "text": text, "result": done }))
        }
        "event" => {
            let key = key()?;
            let kind = text_arg(params, "type")
                .ok_or_else(|| format!("give type: {}", ACTION_TYPES.join(", ")))?;
            let data = params.get("data").cloned().unwrap_or_else(|| json!({}));
            let event = record_action(pool, root, &key, &kind, &data, &writer).await?;
            Ok(json!({
                "text": format!("Recorded {} on {}.", kind, event["key"].as_str().unwrap_or("")),
                "event": event,
            }))
        }
        other => Err(format!(
            "unknown action {other}: get, history, list, put or event"
        )),
    }
}

#[cfg(test)]
#[path = "tracker_tests.rs"]
mod tests;

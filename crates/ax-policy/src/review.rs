//! Policy review queue — pending rules/skills awaiting approve/reject.

use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

use ax_utils::errors::AxError;

use crate::index::index_policy;
use crate::parse::{
    format_validation, parse_rule_file, parse_skill_file, serialize_rule, serialize_skill,
    validation_error_at,
};
use crate::paths::{
    ax_dir_from_project, pending_dir, pending_rules_dir, pending_skills_dir, rule_file,
    SKILL_FILENAME,
};
use crate::store::PolicyStore;
use crate::types::PolicyItemStatus;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingItem {
    pub kind: String,
    pub id: String,
    pub path: String,
    pub status: String,
    pub preview: String,
    pub level_or_description: String,
    /// `queue`: a received file in `.ax/policy/pending` that waits for a
    /// decision. `inPlace`: a rule or skill in policy whose own frontmatter
    /// says `status: pending` (F-007).
    pub origin: String,
}

/// [`PendingItem::origin`] of a file in the review queue folder.
pub const ORIGIN_QUEUE: &str = "queue";
/// [`PendingItem::origin`] of a policy item with `status: pending` in place.
pub const ORIGIN_IN_PLACE: &str = "inPlace";

#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewActionResult {
    pub ok: bool,
    pub kind: String,
    pub id: String,
    pub action: String,
}

/// A pending file that could not be read or parsed. It stays in the queue
/// folder until someone fixes or rejects it; the other items are unaffected.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvalidPending {
    pub kind: String,
    /// The id the file name implies (rule file stem or skill folder name).
    pub id: String,
    pub path: String,
    /// What is wrong, with every failing field.
    pub error: String,
}

/// The review queue: valid items plus the files that failed to parse.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingQueue {
    pub items: Vec<PendingItem>,
    pub invalid: Vec<InvalidPending>,
}

/// Valid pending items. Files that fail to parse are left out; use
/// [`list_pending_report`] to see them.
pub fn list_pending(project_root: &Path) -> Result<Vec<PendingItem>, AxError> {
    Ok(list_pending_report(project_root)?.items)
}

/// Every pending item, with unreadable or unparsable files reported one by
/// one instead of failing the whole queue.
pub fn list_pending_report(project_root: &Path) -> Result<PendingQueue, AxError> {
    let ax_dir = ax_dir_from_project(project_root);
    let mut queue = PendingQueue::default();

    let rules_path = pending_rules_dir(&ax_dir);
    if rules_path.is_dir() {
        for entry in std::fs::read_dir(&rules_path).map_err(|e| AxError::Other(e.to_string()))? {
            let entry = entry.map_err(|e| AxError::Other(e.to_string()))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("mdc") {
                continue;
            }
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let parsed = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|raw| {
                    parse_rule_file(&path, &raw)
                        .map(|doc| (raw, doc))
                        .map_err(|e| format_validation(&e))
                });
            match parsed {
                Ok((raw, doc)) => queue.items.push(PendingItem {
                    kind: "rule".into(),
                    id: doc.frontmatter.id.clone(),
                    path: path.display().to_string(),
                    status: doc.frontmatter.status.clone(),
                    preview: raw.chars().take(400).collect(),
                    level_or_description: doc.frontmatter.level,
                    origin: ORIGIN_QUEUE.into(),
                }),
                Err(error) => queue.invalid.push(InvalidPending {
                    kind: "rule".into(),
                    id: stem,
                    path: path.display().to_string(),
                    error,
                }),
            }
        }
    }

    let skills_path = pending_skills_dir(&ax_dir);
    if skills_path.is_dir() {
        for entry in std::fs::read_dir(&skills_path).map_err(|e| AxError::Other(e.to_string()))? {
            let entry = entry.map_err(|e| AxError::Other(e.to_string()))?;
            if !entry.path().is_dir() {
                continue;
            }
            let skill_path = entry.path().join(SKILL_FILENAME);
            if !skill_path.is_file() {
                continue;
            }
            let parsed = std::fs::read_to_string(&skill_path)
                .map_err(|e| e.to_string())
                .and_then(|raw| {
                    parse_skill_file(&skill_path, &raw)
                        .map(|doc| (raw, doc))
                        .map_err(|e| format_validation(&e))
                });
            match parsed {
                Ok((raw, doc)) => queue.items.push(PendingItem {
                    kind: "skill".into(),
                    id: doc.frontmatter.name.clone(),
                    path: skill_path.display().to_string(),
                    status: doc.frontmatter.status.clone(),
                    preview: raw.chars().take(400).collect(),
                    level_or_description: doc.frontmatter.description,
                    origin: ORIGIN_QUEUE.into(),
                }),
                Err(error) => queue.invalid.push(InvalidPending {
                    kind: "skill".into(),
                    id: entry.file_name().to_string_lossy().to_string(),
                    path: skill_path.display().to_string(),
                    error,
                }),
            }
        }
    }

    queue
        .items
        .sort_by(|a, b| a.kind.cmp(&b.kind).then(a.id.cmp(&b.id)));
    queue
        .invalid
        .sort_by(|a, b| a.kind.cmp(&b.kind).then(a.id.cmp(&b.id)));
    Ok(queue)
}

/// Rules and skills that are in policy with `status: pending` in their own
/// frontmatter (any scope): written by an agent or a person and waiting for
/// approval where they are, outside the queue folder (F-007).
pub async fn list_in_place_pending(store: &PolicyStore) -> Result<Vec<PendingItem>, AxError> {
    let pending = |status: &str| PolicyItemStatus::parse(status) == Some(PolicyItemStatus::Pending);
    let mut items = Vec::new();
    for rule in store.list_rules().await? {
        if pending(&rule.status) {
            items.push(PendingItem {
                kind: "rule".into(),
                id: rule.id,
                path: rule.source_path,
                status: rule.status,
                preview: rule.body.chars().take(400).collect(),
                level_or_description: rule.level,
                origin: ORIGIN_IN_PLACE.into(),
            });
        }
    }
    for skill in store.list_skills().await? {
        if pending(&skill.status) {
            items.push(PendingItem {
                kind: "skill".into(),
                id: skill.name,
                path: skill.source_path,
                status: skill.status,
                preview: skill.body.chars().take(400).collect(),
                level_or_description: skill.description,
                origin: ORIGIN_IN_PLACE.into(),
            });
        }
    }
    items.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.id.cmp(&b.id)));
    Ok(items)
}

/// Everything that waits for a decision: the queue folder (with the files
/// that cannot be read) and the policy items marked `status: pending` in
/// place. What `ax policy review list` and `ax_policy_manage action=pending`
/// show.
pub async fn list_review(store: &PolicyStore) -> Result<PendingQueue, AxError> {
    let mut queue = list_pending_report(store.project_root())?;
    queue.items.extend(list_in_place_pending(store).await?);
    queue.items.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then(a.id.cmp(&b.id))
            .then(a.origin.cmp(&b.origin))
    });
    Ok(queue)
}

/// Approve or reject a policy item marked `status: pending` in place: its
/// status becomes `approved` or `rejected` where it lives (a rejected item is
/// kept, and the matcher skips it). `Ok(None)` when no rule or skill of that
/// id is pending in place.
async fn decide_in_place(
    pool: &SqlitePool,
    project_root: &Path,
    id: &str,
    kind: Option<&str>,
    to: PolicyItemStatus,
) -> Result<Option<&'static str>, AxError> {
    use crate::types::PolicyItemKind;
    let store = PolicyStore::new(pool.clone(), project_root.to_path_buf());
    let pending = |status: &str| PolicyItemStatus::parse(status) == Some(PolicyItemStatus::Pending);
    let rule = kind != Some("skill")
        && store
            .get_rule_doc(id)
            .await?
            .is_some_and(|d| pending(&d.frontmatter.status));
    let skill = kind != Some("rule")
        && store
            .get_skill_doc(id)
            .await?
            .is_some_and(|d| pending(&d.frontmatter.status));
    let picked = match (rule, skill) {
        (true, true) => {
            return Err(AxError::Other(format!(
                "both a rule and a skill named {id} are pending: pass the kind (rule:{id} or skill:{id})"
            )))
        }
        (true, false) => PolicyItemKind::Rule,
        (false, true) => PolicyItemKind::Skill,
        (false, false) => return Ok(None),
    };
    store.set_status(Some(picked), id, to).await?;
    Ok(Some(if picked == PolicyItemKind::Rule {
        "rule"
    } else {
        "skill"
    }))
}

pub fn show_pending(project_root: &Path, id: &str) -> Result<PendingItem, AxError> {
    show_pending_kind(project_root, id, None)
}

/// The pending item with this id. `kind` (`rule` or `skill`) picks one when a
/// rule and a skill share the id; without it the rule comes first.
pub fn show_pending_kind(
    project_root: &Path,
    id: &str,
    kind: Option<&str>,
) -> Result<PendingItem, AxError> {
    validate_review_identity(id, kind)?;
    let wanted = |k: &str| kind.is_none_or(|want| want == k);
    let queue = list_pending_report(project_root)?;
    if let Some(item) = queue
        .items
        .into_iter()
        .find(|i| i.id == id && wanted(&i.kind))
    {
        return Ok(item);
    }
    if let Some(bad) = queue
        .invalid
        .into_iter()
        .find(|i| i.id == id && wanted(&i.kind))
    {
        return Err(AxError::Other(format!(
            "pending {} {id} cannot be read: {}: {}",
            bad.kind, bad.path, bad.error
        )));
    }
    Err(AxError::Other(format!("pending item not found: {id}")))
}

pub async fn approve_pending(
    pool: &SqlitePool,
    project_root: &Path,
    id: &str,
) -> Result<ReviewActionResult, AxError> {
    approve_pending_kind(pool, project_root, id, None).await
}

pub async fn approve_pending_kind(
    pool: &SqlitePool,
    project_root: &Path,
    id: &str,
    kind: Option<&str>,
) -> Result<ReviewActionResult, AxError> {
    validate_review_identity(id, kind)?;
    let ax_dir = ax_dir_from_project(project_root);
    let store = PolicyStore::new(pool.clone(), project_root.to_path_buf());

    let rule_path = rule_file(&pending_rules_dir(&ax_dir), id);
    if kind != Some("skill") && rule_path.is_file() {
        let raw = std::fs::read_to_string(&rule_path).map_err(|e| AxError::Other(e.to_string()))?;
        let mut doc =
            parse_rule_file(&rule_path, &raw).map_err(|e| validation_error_at(&rule_path, &e))?;
        doc.frontmatter.status = PolicyItemStatus::Approved.as_str().into();
        store
            .save_rule(doc.frontmatter, doc.body)
            .await
            .map_err(|e| validation_error_at(&rule_path, &e))?;
        crate::provenance::remove_pending_origin(&rule_path).await?;
        tokio::fs::remove_file(&rule_path)
            .await
            .map_err(|e| AxError::Other(e.to_string()))?;
        index_policy(pool, project_root, false).await?;
        return Ok(ReviewActionResult {
            ok: true,
            kind: "rule".into(),
            id: id.into(),
            action: "approve".into(),
        });
    }

    let skill_path = pending_skills_dir(&ax_dir).join(id).join(SKILL_FILENAME);
    if kind != Some("rule") && skill_path.is_file() {
        let raw =
            std::fs::read_to_string(&skill_path).map_err(|e| AxError::Other(e.to_string()))?;
        let mut doc = parse_skill_file(&skill_path, &raw)
            .map_err(|e| validation_error_at(&skill_path, &e))?;
        doc.frontmatter.status = PolicyItemStatus::Approved.as_str().into();
        store
            .save_skill(doc.frontmatter, doc.body)
            .await
            .map_err(|e| validation_error_at(&skill_path, &e))?;
        let dir = skill_path.parent().map(Path::to_path_buf);
        crate::provenance::remove_pending_origin(&skill_path).await?;
        tokio::fs::remove_file(&skill_path)
            .await
            .map_err(|e| AxError::Other(e.to_string()))?;
        if let Some(d) = dir {
            let _ = std::fs::remove_dir(&d);
        }
        index_policy(pool, project_root, false).await?;
        return Ok(ReviewActionResult {
            ok: true,
            kind: "skill".into(),
            id: id.into(),
            action: "approve".into(),
        });
    }

    // Not in the queue folder: a rule or skill marked pending where it lives.
    if let Some(found) =
        decide_in_place(pool, project_root, id, kind, PolicyItemStatus::Approved).await?
    {
        return Ok(ReviewActionResult {
            ok: true,
            kind: found.into(),
            id: id.into(),
            action: "approve".into(),
        });
    }

    Err(AxError::Other(format!("pending item not found: {id}")))
}

pub async fn reject_pending(
    pool: &SqlitePool,
    project_root: &Path,
    id: &str,
) -> Result<ReviewActionResult, AxError> {
    reject_pending_kind(pool, project_root, id, None).await
}

pub async fn reject_pending_kind(
    pool: &SqlitePool,
    project_root: &Path,
    id: &str,
    kind: Option<&str>,
) -> Result<ReviewActionResult, AxError> {
    validate_review_identity(id, kind)?;
    let ax_dir = ax_dir_from_project(project_root);

    let rule_path = rule_file(&pending_rules_dir(&ax_dir), id);
    if kind != Some("skill") && rule_path.is_file() {
        crate::provenance::remove_pending_origin(&rule_path).await?;
        std::fs::remove_file(&rule_path).map_err(|e| AxError::Other(e.to_string()))?;
        return Ok(ReviewActionResult {
            ok: true,
            kind: "rule".into(),
            id: id.into(),
            action: "reject".into(),
        });
    }

    let skill_dir = pending_skills_dir(&ax_dir).join(id);
    let skill_path = skill_dir.join(SKILL_FILENAME);
    if kind != Some("rule") && skill_path.is_file() {
        crate::provenance::remove_pending_origin(&skill_path).await?;
        std::fs::remove_file(&skill_path).map_err(|e| AxError::Other(e.to_string()))?;
        let _ = std::fs::remove_dir(&skill_dir);
        return Ok(ReviewActionResult {
            ok: true,
            kind: "skill".into(),
            id: id.into(),
            action: "reject".into(),
        });
    }

    // A rule or skill marked pending in place is kept, as `rejected`.
    if let Some(found) =
        decide_in_place(pool, project_root, id, kind, PolicyItemStatus::Rejected).await?
    {
        return Ok(ReviewActionResult {
            ok: true,
            kind: found.into(),
            id: id.into(),
            action: "reject".into(),
        });
    }

    Err(AxError::Other(format!("pending item not found: {id}")))
}

fn validate_review_identity(id: &str, kind: Option<&str>) -> Result<(), AxError> {
    if id.is_empty()
        || id == "."
        || id == ".."
        || id.contains(['/', '\\'])
        || kind.is_some_and(|k| k != "rule" && k != "skill")
    {
        return Err(AxError::Other("invalid review identity".into()));
    }
    Ok(())
}

/// Diff helper: local active body vs pending body for UI.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingDiff {
    pub kind: String,
    pub id: String,
    pub pending_body: String,
    pub local_body: Option<String>,
    pub pending_raw: String,
    pub local_raw: Option<String>,
}

/// The pending item next to the active item it would replace. The active
/// side is looked up the same way the store reads it (index row first, then
/// every policy layer), so items in `.agents/`, other scope folders or only in
/// the database are found.
pub async fn pending_diff(
    store: &PolicyStore,
    id: &str,
    kind: Option<&str>,
) -> Result<PendingDiff, AxError> {
    let item = show_pending_kind(store.project_root(), id, kind)?;
    let pending_raw =
        std::fs::read_to_string(&item.path).map_err(|e| AxError::Other(e.to_string()))?;
    let pending_path = Path::new(&item.path);

    if item.kind == "rule" {
        let pending_doc = parse_rule_file(pending_path, &pending_raw)
            .map_err(|e| validation_error_at(pending_path, &e))?;
        let local = store.get_rule_doc(id).await?;
        return Ok(PendingDiff {
            kind: "rule".into(),
            id: id.into(),
            pending_body: pending_doc.body,
            local_body: local.as_ref().map(|d| d.body.clone()),
            pending_raw,
            local_raw: local.map(|d| local_text(&d.source_path, d.raw)),
        });
    }

    let pending_doc = parse_skill_file(pending_path, &pending_raw)
        .map_err(|e| validation_error_at(pending_path, &e))?;
    let local = store.get_skill_doc(id).await?;
    Ok(PendingDiff {
        kind: "skill".into(),
        id: id.into(),
        pending_body: pending_doc.body,
        local_body: local.as_ref().map(|d| d.body.clone()),
        pending_raw,
        local_raw: local.map(|d| local_text(&d.source_path, d.raw)),
    })
}

/// The active item's text as it is on disk, or the stored text for an item
/// that lives only in the database.
fn local_text(source_path: &str, stored: String) -> String {
    std::fs::read_to_string(source_path).unwrap_or(stored)
}

/// Ensure pending dirs exist (for UI / import).
pub fn ensure_pending_dirs(project_root: &Path) -> Result<PathBuf, AxError> {
    let ax_dir = ax_dir_from_project(project_root);
    std::fs::create_dir_all(pending_rules_dir(&ax_dir))
        .map_err(|e| AxError::Other(e.to_string()))?;
    std::fs::create_dir_all(pending_skills_dir(&ax_dir))
        .map_err(|e| AxError::Other(e.to_string()))?;
    Ok(pending_dir(&ax_dir))
}

/// One waiting item with everything a reviewer needs: the received text, the
/// active text when there is one, the effect of approving, where it came
/// from, and the fields that differ.
pub async fn pending_details(
    store: &PolicyStore,
    item: &PendingItem,
) -> Result<serde_json::Value, AxError> {
    let incoming = tokio::fs::read_to_string(&item.path)
        .await
        .map_err(|e| AxError::Other(e.to_string()))?;
    let path = std::path::Path::new(&item.path);
    let (normalized, current, scope) = if item.kind == "rule" {
        let mut doc = parse_rule_file(path, &incoming).map_err(|e| AxError::Other(e.error))?;
        doc.frontmatter.status = "approved".into();
        let scope = doc.frontmatter.scope.clone();
        let current = store.get_rule_doc(&item.id).await?.map(|mut local| {
            local.frontmatter.status = "approved".into();
            serialize_rule(&local.frontmatter, &local.body)
        });
        (serialize_rule(&doc.frontmatter, &doc.body), current, scope)
    } else {
        let mut doc = parse_skill_file(path, &incoming).map_err(|e| AxError::Other(e.error))?;
        doc.frontmatter.status = "approved".into();
        let scope = doc.frontmatter.scope.clone();
        let current = store.get_skill_doc(&item.id).await?.map(|mut local| {
            local.frontmatter.status = "approved".into();
            serialize_skill(&local.frontmatter, &local.body)
        });
        (serialize_skill(&doc.frontmatter, &doc.body), current, scope)
    };
    let effect = match &current {
        None => "new",
        Some(local) if local == &normalized => "duplicate",
        Some(_) => "replacement",
    };
    let mut value = serde_json::to_value(item).map_err(|e| AxError::Other(e.to_string()))?;
    value["effect"] = effect.into();
    let origin = crate::provenance::pending_origin(path, &incoming)
        .await
        .unwrap_or_else(|| "Origin was not recorded for this content".into());
    value["incomingContent"] = incoming.into();
    value["currentContent"] = current.into();
    value["scope"] = scope.into();
    value["origin"] = origin.into();
    let comparison = value["currentContent"]
        .as_str()
        .map(|local| -> Result<Vec<String>, AxError> {
            let path = std::path::Path::new(&item.path);
            let (pending, active) = if item.kind == "rule" {
                let pending =
                    parse_rule_file(path, &normalized).map_err(|e| AxError::Other(e.error))?;
                let active = parse_rule_file(path, local).map_err(|e| AxError::Other(e.error))?;
                (
                    serde_json::json!({"settings":pending.frontmatter,"body":pending.body}),
                    serde_json::json!({"settings":active.frontmatter,"body":active.body}),
                )
            } else {
                let pending =
                    parse_skill_file(path, &normalized).map_err(|e| AxError::Other(e.error))?;
                let active = parse_skill_file(path, local).map_err(|e| AxError::Other(e.error))?;
                (
                    serde_json::json!({"settings":pending.frontmatter,"body":pending.body}),
                    serde_json::json!({"settings":active.frontmatter,"body":active.body}),
                )
            };
            let mut fields = Vec::new();
            if pending["body"] != active["body"] {
                fields.push("body".to_string());
            }
            for name in pending["settings"]
                .as_object()
                .into_iter()
                .flat_map(|object| object.keys())
                .chain(
                    active["settings"]
                        .as_object()
                        .into_iter()
                        .flat_map(|object| object.keys()),
                )
            {
                if pending["settings"][name] != active["settings"][name] && !fields.contains(name) {
                    fields.push(name.clone());
                }
            }
            Ok(fields)
        })
        .transpose()?
        .unwrap_or_default();
    value["changedFields"] = serde_json::json!(comparison);
    Ok(value)
}

/// Refuses a decision when the item, or the active version it would replace,
/// is no longer what the reviewer was shown. Without `expected_incoming`
/// nothing is compared.
pub async fn verify_pending_snapshot(
    store: &PolicyStore,
    id: &str,
    kind: Option<&str>,
    expected_incoming: Option<&str>,
    expected_current: Option<&str>,
) -> Result<(), String> {
    let Some(incoming) = expected_incoming else {
        return Ok(());
    };
    let items = list_pending(store.project_root()).map_err(|e| e.to_string())?;
    let item = items
        .iter()
        .find(|item| item.id == id && kind.is_none_or(|kind| item.kind == kind))
        .ok_or_else(|| "Review item is no longer pending. Refresh the queue.".to_string())?;
    let value = pending_details(store, item)
        .await
        .map_err(|e| e.to_string())?;
    if value["incomingContent"].as_str() != Some(incoming)
        || value["currentContent"].as_str() != expected_current
    {
        return Err("Policy changed since inspection. Refresh and review it again.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_store(root: &Path) -> PolicyStore {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        ax_db::schema::apply_initial_schema(&pool).await.unwrap();
        ax_db::migrations::run_migrations(&pool, 0).await.unwrap();
        PolicyStore::new(pool, root.to_path_buf())
    }

    fn queue_with_one_bad_file_each() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let ax_dir = ax_dir_from_project(root.path());
        let rules = pending_rules_dir(&ax_dir);
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            rules.join("good.mdc"),
            "---\nid: good\nlevel: INFO\nalwaysApply: true\nstatus: pending\n---\nGood rule\n",
        )
        .unwrap();
        std::fs::write(
            rules.join("bad.mdc"),
            "---\nid: bad\nalwaysApply: true\nstatus: pending\n---\nNo level\n",
        )
        .unwrap();
        let skills = pending_skills_dir(&ax_dir);
        std::fs::create_dir_all(skills.join("good-skill")).unwrap();
        std::fs::create_dir_all(skills.join("bad-skill")).unwrap();
        std::fs::write(
            skills.join("good-skill").join(SKILL_FILENAME),
            "---\nname: good-skill\ndescription: fine\nstatus: pending\n---\nGood skill\n",
        )
        .unwrap();
        std::fs::write(
            skills.join("bad-skill").join(SKILL_FILENAME),
            "---\nname: bad-skill\nstatus: pending\n---\nNo description\n",
        )
        .unwrap();
        root
    }

    /// F-007: a rule or skill whose own frontmatter says `status: pending`
    /// is listed for review next to the queue, and approve and reject decide
    /// it where it lives.
    #[tokio::test]
    async fn items_pending_in_place_are_listed_approved_and_rejected() {
        let root = queue_with_one_bad_file_each();
        let store = test_store(root.path()).await;
        let rules = root.path().join(".agents/rules");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            rules.join("waits.mdc"),
            "---\nid: waits\nlevel: WARNING\ntriggers: [\"deploy the site\"]\nstatus: pending\n---\nWait for review.\n",
        )
        .unwrap();
        std::fs::write(
            rules.join("live.mdc"),
            "---\nid: live\nlevel: INFO\ntriggers: [\"deploy the site\"]\n---\nLive.\n",
        )
        .unwrap();
        let skill = root.path().join(".agents/skills/drafted");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(
            skill.join(SKILL_FILENAME),
            "---\nname: drafted\ndescription: A drafted skill\nstatus: pending\n---\nDraft.\n",
        )
        .unwrap();
        index_policy(store.pool(), root.path(), true).await.unwrap();

        // The old queue-only listing missed them.
        assert!(list_pending(root.path())
            .unwrap()
            .iter()
            .all(|i| i.id != "waits" && i.id != "drafted"));
        let review = list_review(&store).await.unwrap();
        let listed: Vec<(&str, &str, &str)> = review
            .items
            .iter()
            .map(|i| (i.kind.as_str(), i.id.as_str(), i.origin.as_str()))
            .collect();
        assert_eq!(
            listed,
            vec![
                ("rule", "good", ORIGIN_QUEUE),
                ("rule", "waits", ORIGIN_IN_PLACE),
                ("skill", "drafted", ORIGIN_IN_PLACE),
                ("skill", "good-skill", ORIGIN_QUEUE),
            ]
        );

        let match_waits = |store: &PolicyStore| {
            let pool = store.pool().clone();
            let cwd = root.path().to_path_buf();
            async move {
                crate::matcher::match_policy(
                    &pool,
                    &crate::types::MatchInput {
                        prompt: "deploy the site".into(),
                        cwd,
                        open_files: Vec::new(),
                        changed_files: Vec::new(),
                    },
                )
                .await
                .unwrap()
                .rules
                .iter()
                .any(|r| r.id == "waits")
            }
        };
        assert!(!match_waits(&store).await, "a pending rule is not matched");

        let approved = approve_pending_kind(store.pool(), root.path(), "waits", None)
            .await
            .unwrap();
        assert_eq!(
            (approved.kind.as_str(), approved.action.as_str()),
            ("rule", "approve")
        );
        let text = std::fs::read_to_string(rules.join("waits.mdc")).unwrap();
        assert!(text.contains("status: approved"), "{text}");
        assert!(match_waits(&store).await, "an approved rule is matched");

        let rejected = reject_pending_kind(store.pool(), root.path(), "drafted", Some("skill"))
            .await
            .unwrap();
        assert_eq!(rejected.kind, "skill");
        let text = std::fs::read_to_string(skill.join(SKILL_FILENAME)).unwrap();
        assert!(
            text.contains("status: rejected"),
            "kept, as rejected: {text}"
        );

        let left: Vec<String> = list_review(&store)
            .await
            .unwrap()
            .items
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(left, vec!["good".to_string(), "good-skill".to_string()]);
        // An approved item is not pending any more: approving it again is refused.
        assert!(
            approve_pending_kind(store.pool(), root.path(), "live", None)
                .await
                .is_err()
        );
    }

    #[test]
    fn one_bad_pending_file_does_not_hide_the_others() {
        let root = queue_with_one_bad_file_each();
        let items = list_pending(root.path()).unwrap();
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["good", "good-skill"]);
    }

    #[tokio::test]
    async fn a_good_item_can_be_diffed_next_to_a_bad_one() {
        let root = queue_with_one_bad_file_each();
        let store = test_store(root.path()).await;
        let diff = pending_diff(&store, "good", None).await.unwrap();
        assert_eq!(diff.pending_body.trim(), "Good rule");
        let diff = pending_diff(&store, "good-skill", None).await.unwrap();
        assert_eq!(diff.pending_body.trim(), "Good skill");
    }

    #[tokio::test]
    async fn the_diff_shows_an_active_rule_that_lives_in_agents() {
        let root = queue_with_one_bad_file_each();
        let store = test_store(root.path()).await;
        let active = crate::agents_share::agents_dir(root.path()).join("rules");
        std::fs::create_dir_all(&active).unwrap();
        std::fs::write(
            active.join("good.mdc"),
            "---\nid: good\nlevel: INFO\nalwaysApply: true\n---\nOld rule\n",
        )
        .unwrap();
        let diff = pending_diff(&store, "good", None).await.unwrap();
        assert_eq!(diff.local_body.as_deref().map(str::trim), Some("Old rule"));
        assert!(diff.local_raw.unwrap().contains("Old rule"));
    }

    #[tokio::test]
    async fn the_kind_picks_the_skill_when_a_rule_shares_its_id() {
        let root = queue_with_one_bad_file_each();
        let ax_dir = ax_dir_from_project(root.path());
        let skills = pending_skills_dir(&ax_dir);
        std::fs::create_dir_all(skills.join("good")).unwrap();
        std::fs::write(
            skills.join("good").join(SKILL_FILENAME),
            "---\nname: good\ndescription: same id\nstatus: pending\n---\nSkill body\n",
        )
        .unwrap();
        assert_eq!(show_pending(root.path(), "good").unwrap().kind, "rule");
        let item = show_pending_kind(root.path(), "good", Some("skill")).unwrap();
        assert_eq!(item.kind, "skill");
        let store = test_store(root.path()).await;
        let diff = pending_diff(&store, "good", Some("skill")).await.unwrap();
        assert_eq!(diff.kind, "skill");
        assert_eq!(diff.pending_body.trim(), "Skill body");
    }

    #[tokio::test]
    async fn showing_a_bad_item_names_its_file_and_field() {
        let root = queue_with_one_bad_file_each();
        let store = test_store(root.path()).await;
        let err = show_pending(root.path(), "bad").unwrap_err().to_string();
        assert!(err.contains("bad.mdc"), "{err}");
        assert!(err.contains("level: required"), "{err}");
        let err = pending_diff(&store, "bad-skill", None)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("bad-skill"), "{err}");
        assert!(err.contains("description: required"), "{err}");
    }

    #[tokio::test]
    async fn approving_a_bad_item_names_its_file_and_field() {
        let root = queue_with_one_bad_file_each();
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        ax_db::schema::apply_initial_schema(&pool).await.unwrap();
        ax_db::migrations::run_migrations(&pool, 0).await.unwrap();
        let err = approve_pending(&pool, root.path(), "bad")
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("bad.mdc"), "{err}");
        assert!(err.contains("level: required"), "{err}");
    }
}

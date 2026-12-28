//! `ax_artifact` and `ax_intel`: the artifact layer and the project
//! intelligence of a project, both kept in its `.ax/` folder (outside git,
//! per person). `ax artifact` and `ax intel` give the same answers.

use std::path::Path;

use ax_memory::artifacts::{self, Change, NewArtifact};
use ax_memory::intel::{self, Proposal, Proposed};
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

/// `ax_artifact` actions that change an artifact.
pub const ARTIFACT_WRITE_ACTIONS: &[&str] = &["create", "update", "restore", "delete"];
/// `ax_intel` actions that change something.
pub const INTEL_WRITE_ACTIONS: &[&str] = &[
    "propose",
    "accept",
    "dismiss",
    "edit",
    "dedupe",
    "promote",
    "scan_sessions",
    "import_host",
];

fn text(params: &Value, key: &str) -> String {
    params
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn opt_text(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(Value::as_str).map(str::to_string)
}

fn number(params: &Value, key: &str) -> Result<Option<u32>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .or_else(|| {
                v.as_str()
                    .and_then(|s| s.trim_start_matches('v').parse().ok())
            })
            .map(Some)
            .ok_or_else(|| format!("{key} must be a version number")),
    }
}

fn session_of(params: &Value) -> Option<String> {
    opt_text(params, "session")
        .or_else(|| opt_text(params, crate::tools::CHAT_ARG))
        .filter(|s| !s.trim().is_empty())
}

fn page(params: &Value) -> (usize, usize) {
    let limit = params
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(50)
        .clamp(1, 200) as usize;
    let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    (limit, offset)
}

/// Bytes an `attachment` fetch returns inline (base64) at most.
const INLINE_ATTACHMENT_BYTES: u64 = 5 * 1024 * 1024;

/// The `attachments` argument: `[{path, name?}]` (a file on this machine) or
/// `[{name, dataBase64}]` (bytes, the only form remote callers may send).
fn attachments_of(params: &Value, root: &Path) -> Result<Vec<artifacts::NewAttachment>, String> {
    use base64::Engine as _;
    let Some(list) = params.get("attachments") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or("attachments is a list of {path} or {name, dataBase64}")?;
    let mut out = Vec::new();
    for item in list {
        let (name, path, data) = match item {
            Value::String(path) => (None, Some(path.as_str()), None),
            Value::Object(_) => (
                item.get("name").and_then(Value::as_str),
                item.get("path").and_then(Value::as_str),
                item.get("dataBase64").and_then(Value::as_str),
            ),
            _ => return Err("attachments is a list of {path} or {name, dataBase64}".into()),
        };
        let source = match (path, data) {
            (Some(path), None) => {
                let path = Path::new(path);
                artifacts::AttachmentSource::Path(if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    root.join(path)
                })
            }
            (None, Some(data)) => artifacts::AttachmentSource::Bytes(
                base64::engine::general_purpose::STANDARD
                    .decode(data.trim())
                    .map_err(|e| {
                        format!(
                            "attachment {}: dataBase64 is not base64: {e}",
                            name.unwrap_or("?")
                        )
                    })?,
            ),
            _ => return Err("each attachment gives path or dataBase64 (with name)".into()),
        };
        out.push(artifacts::NewAttachment {
            name: name.map(str::to_string),
            source,
        });
    }
    Ok(out)
}

/// Whether an `ax_artifact` call names a file on the server (`attachments[].path`).
pub fn attachments_name_paths(params: &Value) -> bool {
    params
        .get("attachments")
        .and_then(Value::as_array)
        .is_some_and(|list| {
            list.iter()
                .any(|a| a.is_string() || a.get("path").is_some())
        })
}

fn attachment_lines(list: &[artifacts::Attachment]) -> String {
    list.iter()
        .map(|a| {
            format!(
                "- {} ({}, {} bytes, sha256 {})",
                a.name,
                a.mime,
                a.size,
                &a.sha256[..12.min(a.sha256.len())]
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn meta_json(m: &artifacts::ArtifactMeta) -> Value {
    serde_json::to_value(m).unwrap_or(Value::Null)
}

/// `ax_artifact`: create, update (a new version), list, get, diff, restore,
/// search and delete the artifacts of the project at `root`.
pub fn artifact_call(root: &Path, params: &Value) -> Result<Value, String> {
    let slug = text(params, "slug");
    let need_slug = || {
        if slug.trim().is_empty() {
            Err("give slug: the artifact's name, as list shows it".to_string())
        } else {
            Ok(())
        }
    };
    match params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("list")
    {
        "list" => {
            let topic = text(params, "topic");
            let query = text(params, "query");
            let all: Vec<artifacts::ArtifactMeta> = if !query.trim().is_empty() {
                artifacts::search(root, &query, 500)
                    .into_iter()
                    .map(|h| h.meta)
                    .collect()
            } else if !topic.trim().is_empty() {
                artifacts::for_topic(root, &topic)
            } else {
                artifacts::list(root)
            };
            let kind = text(params, "kind");
            let all: Vec<artifacts::ArtifactMeta> = if kind.trim().is_empty() {
                all
            } else {
                all.into_iter().filter(|m| m.kind == kind.trim()).collect()
            };
            let (limit, offset) = page(params);
            let total = all.len();
            let rows: Vec<&artifacts::ArtifactMeta> = all.iter().skip(offset).take(limit).collect();
            let mut listing = String::new();
            if total == 0 {
                listing.push_str(&format!(
                    "No artifacts yet. Create one with action=create; it is kept in {}/.",
                    artifacts::ARTIFACTS_DIR
                ));
            }
            for m in &rows {
                let files = m
                    .versions
                    .iter()
                    .find(|v| v.version == m.latest)
                    .map_or(0, |v| v.attachments.len());
                listing.push_str(&format!(
                    "- {} \"{}\" ({}, v{}, updated {}){}{}\n",
                    m.slug,
                    m.title,
                    m.kind,
                    m.latest,
                    m.updated.get(..10).unwrap_or(&m.updated),
                    if m.topic.is_empty() {
                        String::new()
                    } else {
                        format!(", topic {}", m.topic)
                    },
                    if files == 0 {
                        String::new()
                    } else {
                        format!(", {files} attachment(s)")
                    }
                ));
            }
            Ok(json!({
                "text": listing.trim_end(),
                "folder": artifacts::ARTIFACTS_DIR,
                "total": total,
                "offset": offset,
                "nextOffset": (offset + rows.len() < total).then_some(offset + rows.len()),
                "artifacts": rows.iter().map(|m| meta_json(m)).collect::<Vec<_>>(),
            }))
        }
        "search" => {
            let query = text(params, "query");
            if query.trim().is_empty() {
                return Err("give query".into());
            }
            let hits = artifacts::search(root, &query, page(params).0);
            let listing: Vec<String> = hits
                .iter()
                .map(|h| {
                    format!(
                        "- {} \"{}\" ({}): {}",
                        h.meta.slug, h.meta.title, h.meta.kind, h.snippet
                    )
                })
                .collect();
            Ok(json!({
                "text": if listing.is_empty() { "No artifact matches.".to_string() } else { listing.join("\n") },
                "hits": hits,
            }))
        }
        "get" => {
            need_slug()?;
            let got = artifacts::get(root, &slug, number(params, "version")?)?;
            let mut text = format!("# {} (v{} of {}, {})\n\n{}", got.meta.title, got.version, got.meta.latest, got.meta.kind, got.body);
            if !got.attachments.is_empty() {
                text.push_str(&format!(
                    "\n\nAttachments (action=attachment, name):\n{}",
                    attachment_lines(&got.attachments)
                ));
            }
            Ok(json!({
                "text": text,
                "artifact": meta_json(&got.meta),
                "version": got.version,
                "body": got.body,
                "attachments": got.attachments,
            }))
        }
        "attachment" => {
            need_slug()?;
            let name = text(params, "name");
            if name.trim().is_empty() {
                return Err("give name: the attachment, as get lists it".into());
            }
            let (found, path) = artifacts::attachment(root, &slug, &name, number(params, "version")?)?;
            let mut value = json!({
                "text": format!("{} of {}: {} bytes, {}, sha256 {}, at {}", found.name, slug, found.size, found.mime, found.sha256, path.display()),
                "attachment": found,
                "path": path.display().to_string(),
            });
            if params.get("base64").and_then(Value::as_bool) == Some(true) {
                use base64::Engine as _;
                if found.size > INLINE_ATTACHMENT_BYTES {
                    return Err(format!(
                        "{} is {} bytes; base64 returns at most {INLINE_ATTACHMENT_BYTES}",
                        found.name, found.size
                    ));
                }
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                value["dataBase64"] = json!(base64::engine::general_purpose::STANDARD.encode(bytes));
            }
            Ok(value)
        }
        "create" => {
            let meta = artifacts::create(
                root,
                NewArtifact {
                    title: text(params, "title"),
                    kind: text(params, "kind"),
                    topic: text(params, "topic"),
                    body: text(params, "body"),
                    session: session_of(params),
                    slug: slug.clone(),
                    attachments: attachments_of(params, root)?,
                },
            )?;
            Ok(json!({
                "text": format!("Created artifact {} \"{}\" (v1) in {}/{}.", meta.slug, meta.title, artifacts::ARTIFACTS_DIR, meta.slug),
                "artifact": meta_json(&meta),
            }))
        }
        "update" => {
            need_slug()?;
            let before = artifacts::get(root, &slug, None)?.meta.latest;
            let meta = artifacts::update(
                root,
                &slug,
                Change {
                    body: text(params, "body"),
                    session: session_of(params),
                    note: text(params, "note"),
                    title: opt_text(params, "title"),
                    topic: opt_text(params, "topic"),
                    kind: opt_text(params, "kind"),
                    attachments: attachments_of(params, root)?,
                    remove_attachments: params
                        .get("removeAttachments")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                        .unwrap_or_default(),
                },
            )?;
            let said = if meta.latest == before {
                format!(
                    "Artifact {} is unchanged (still v{}).",
                    meta.slug, meta.latest
                )
            } else {
                format!("Saved artifact {} as v{}.", meta.slug, meta.latest)
            };
            Ok(json!({ "text": said, "artifact": meta_json(&meta) }))
        }
        "diff" => {
            need_slug()?;
            let meta = artifacts::get(root, &slug, None)?.meta;
            let to = number(params, "to")?.unwrap_or(meta.latest);
            let from = number(params, "from")?.unwrap_or(to.saturating_sub(1).max(1));
            let diff = artifacts::diff(root, &slug, from, to)?;
            Ok(json!({
                "text": if diff.is_empty() { format!("v{from} and v{to} of {slug} are the same.") } else { diff.clone() },
                "diff": diff,
                "from": from,
                "to": to,
            }))
        }
        "restore" => {
            need_slug()?;
            let version = number(params, "version")?.ok_or("give version: the one to restore")?;
            let meta = artifacts::restore(root, &slug, version, session_of(params))?;
            Ok(json!({
                "text": format!("Restored v{version} of {} as v{}.", meta.slug, meta.latest),
                "artifact": meta_json(&meta),
            }))
        }
        "delete" => {
            need_slug()?;
            let gone = artifacts::delete_report(root, &slug)?;
            let text = if !gone.deleted {
                format!("No artifact \"{slug}\".")
            } else if gone.kept.is_empty() {
                format!("Deleted artifact {slug} with every version and attachment.")
            } else {
                format!(
                    "Deleted artifact {slug} with every version and attachment; kept what ax did not write: {}.",
                    gone.kept.join(", ")
                )
            };
            Ok(json!({ "text": text, "deleted": gone.deleted, "kept": gone.kept }))
        }
        other => Err(format!(
            "unknown action {other}: list, search, get, attachment, create, update, diff, restore or delete"
        )),
    }
}

// ---------------------------------------------------------------- ax_intel

/// Memory kinds that count as decisions for the earlier-work block.
const DECISION_KINDS: &str = "('decision','convention','fix','lesson','preference','note')";

/// Up to `limit` enabled memories whose title or tags hold every word of `topic`.
pub async fn topic_memories(
    pool: &SqlitePool,
    topic: &str,
    limit: usize,
) -> Vec<intel::BlockMemory> {
    let words: Vec<String> = topic
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut sql = format!(
        "SELECT id, kind, title FROM memories WHERE enabled = 1 AND kind IN {DECISION_KINDS}"
    );
    for _ in &words {
        sql.push_str(" AND (lower(title) LIKE ? OR lower(tags) LIKE ?)");
    }
    sql.push_str(" ORDER BY updated_at DESC LIMIT ?");
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for w in &words {
        let like = format!("%{w}%");
        q = q.bind(like.clone()).bind(like);
    }
    q.bind(limit as i64)
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| intel::BlockMemory {
            id: r.try_get("id").unwrap_or_default(),
            kind: r.try_get("kind").unwrap_or_default(),
            title: r.try_get("title").unwrap_or_default(),
        })
        .collect()
}

/// Up to `limit` enabled memories that the turns of a feature left: a decision,
/// a fix, a lesson or a convention written in one of them.
pub async fn feature_memories(
    pool: &SqlitePool,
    handoff: &intel::handoff::FeatureHandoff,
    limit: usize,
) -> Vec<intel::BlockMemory> {
    let keys: Vec<(&str, &str)> = handoff
        .counted
        .iter()
        .map(|turn| (turn.session_id.as_str(), turn.turn_id.as_str()))
        .take(100)
        .collect();
    if keys.is_empty() {
        return Vec::new();
    }
    let pairs = vec!["(session_id = ? AND turn_id = ?)"; keys.len()].join(" OR ");
    let sql = format!(
        "SELECT id, kind, title FROM memories WHERE enabled = 1 AND kind IN {DECISION_KINDS} AND ({pairs}) ORDER BY updated_at DESC LIMIT ?"
    );
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for (session, turn) in &keys {
        q = q.bind(session.to_string()).bind(turn.to_string());
    }
    q.bind(limit as i64)
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| intel::BlockMemory {
            id: r.try_get("id").unwrap_or_default(),
            kind: r.try_get("kind").unwrap_or_default(),
            title: r.try_get("title").unwrap_or_default(),
        })
        .collect()
}

/// Enabled durable memories, newest first. The automatic records (turns, documents,
/// file changes, graph diffs, activity, episodes) are left out: their texts come
/// from one template, so "added doc x.json" and "removed doc x.json" would look
/// like duplicates of each other.
async fn durable_memories(pool: &SqlitePool) -> Vec<(String, String, String, i64)> {
    let skipped = ax_memory::RECALL_ONLY_KINDS
        .iter()
        .chain(["episode"].iter())
        .map(|k| format!("'{k}'"))
        .collect::<Vec<_>>()
        .join(",");
    // The list is ax's own constant kind names, never input.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT id, title, body, updated_at FROM memories
         WHERE enabled = 1 AND kind NOT IN ({skipped})
         ORDER BY updated_at DESC LIMIT 3000"
    )))
    .fetch_all(pool)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| {
        (
            r.try_get("id").unwrap_or_default(),
            r.try_get("title").unwrap_or_default(),
            r.try_get("body").unwrap_or_default(),
            r.try_get("updated_at").unwrap_or_default(),
        )
    })
    .collect()
}

async fn cue_owner(pool: &SqlitePool, trigger: &str) -> Option<String> {
    let cue = ax_memory::normalize_cue(trigger)?;
    sqlx::query_scalar(
        "SELECT c.memory_id FROM memory_cues c JOIN memories m ON m.id = c.memory_id
         WHERE c.cue = ? AND m.enabled = 1 ORDER BY m.updated_at DESC LIMIT 1",
    )
    .bind(cue)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
}

/// The vault memory a proposal repeats: the same trigger, the same title, or
/// nearly the same words.
pub async fn vault_duplicate(pool: &SqlitePool, p: &Proposal) -> Option<String> {
    if !p.trigger.trim().is_empty() {
        if let Some(id) = cue_owner(pool, &p.trigger).await {
            return Some(id);
        }
    }
    durable_memories(pool)
        .await
        .into_iter()
        .find(|(_, title, body, _)| intel::is_duplicate(title, body, "", &p.title, &p.body, ""))
        .map(|(id, ..)| id)
}

fn proposal_json(p: &Proposal) -> Value {
    serde_json::to_value(p).unwrap_or(Value::Null)
}

fn turn_json(d: &intel::TurnDigest) -> Value {
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// Accepts a proposal: a new memory with its trigger, or, when the vault
/// already holds it, a merge into that memory (the trigger is added to it).
async fn accept(root: &Path, pool: &SqlitePool, p: &Proposal) -> Result<Value, String> {
    if let Some(existing) = vault_duplicate(pool, p).await {
        if !p.trigger.trim().is_empty() {
            if let Ok(Some(row)) = ax_memory::get(pool, &existing).await {
                let mut cues = ax_memory::cues_for(pool, &existing)
                    .await
                    .unwrap_or_default();
                cues.push(p.trigger.clone());
                let _ = ax_memory::brain::register_cues(pool, &row, &cues).await;
            }
        }
        let settled = intel::settle(root, &p.id, "merged", &existing)?;
        return Ok(json!({
            "text": format!("The vault already holds this as {existing}; the proposal is merged into it."),
            "proposal": proposal_json(&settled),
            "memoryId": existing,
            "merged": true,
        }));
    }
    let mut tags = vec!["proposal".to_string()];
    if !p.topic.is_empty() {
        tags.push(p.topic.clone());
    }
    let triggers: Vec<String> = [p.trigger.clone()]
        .into_iter()
        .filter(|t| !t.trim().is_empty())
        .collect();
    let row = ax_memory::remember_with_triggers(
        pool,
        ax_memory::RememberInput {
            title: p.title.clone(),
            body: p.body.clone(),
            kind: Some(if p.kind == "preference" {
                "convention".into()
            } else {
                p.kind.clone()
            }),
            tags,
            files: Vec::new(),
            source: Some("intel".into()),
        },
        &triggers,
    )
    .await
    .map_err(|e| e.to_string())?;
    if !p.topic.is_empty() {
        let _ = ax_memory::project_notes::append(root, &p.topic, &p.title, "");
    }
    let settled = intel::settle(root, &p.id, "accepted", &row.id)?;
    Ok(json!({
        "text": format!("Saved memory {} \"{}\"{}.", row.id, row.title, if triggers.is_empty() { String::new() } else { format!(" with trigger {}", triggers[0]) }),
        "proposal": proposal_json(&settled),
        "memoryId": row.id,
        "merged": false,
    }))
}

/// Groups of vault memories that say the same thing: one is kept (the newest),
/// the others are turned off and linked to it. `apply` false only lists them.
async fn dedupe_vault(pool: &SqlitePool, apply: bool) -> Result<Value, String> {
    let rows = durable_memories(pool).await;
    let mut cue_rows: std::collections::HashMap<String, Vec<String>> = Default::default();
    for r in sqlx::query("SELECT memory_id, cue FROM memory_cues WHERE source = 'trigger'")
        .fetch_all(pool)
        .await
        .unwrap_or_default()
    {
        let id: String = r.try_get("memory_id").unwrap_or_default();
        let cue: String = r.try_get("cue").unwrap_or_default();
        cue_rows.entry(id).or_default().push(cue);
    }
    let mut taken = vec![false; rows.len()];
    let mut groups = Vec::new();
    for i in 0..rows.len() {
        if taken[i] {
            continue;
        }
        let mut group = vec![i];
        for j in (i + 1)..rows.len() {
            if taken[j] {
                continue;
            }
            let shared_cue = cue_rows.get(&rows[i].0).is_some_and(|a| {
                cue_rows
                    .get(&rows[j].0)
                    .is_some_and(|b| a.iter().any(|c| b.contains(c)))
            });
            if shared_cue
                || intel::is_duplicate(&rows[i].1, &rows[i].2, "", &rows[j].1, &rows[j].2, "")
            {
                group.push(j);
                taken[j] = true;
            }
        }
        if group.len() > 1 {
            groups.push(group);
        }
    }
    let mut out = Vec::new();
    for group in &groups {
        // `rows` is newest first: the first is kept.
        let keep = &rows[group[0]];
        let others: Vec<&(String, String, String, i64)> =
            group[1..].iter().map(|&k| &rows[k]).collect();
        if apply {
            for other in &others {
                ax_memory::set_enabled(pool, &other.0, false)
                    .await
                    .map_err(|e| e.to_string())?;
                let _ = ax_memory::link_memories(pool, &keep.0, &other.0, "supersedes").await;
            }
        }
        out.push(json!({
            "keep": { "id": keep.0, "title": keep.1 },
            "merged": others.iter().map(|o| json!({ "id": o.0, "title": o.1 })).collect::<Vec<_>>(),
        }));
    }
    let text = if out.is_empty() {
        "No duplicate memories.".to_string()
    } else if apply {
        format!("Merged {} group(s): the newest memory of each is kept, the others are off and linked to it (supersedes).", out.len())
    } else {
        format!(
            "{} group(s) of duplicate memories; call again with apply=true to merge them.",
            out.len()
        )
    };
    Ok(json!({ "text": text, "groups": out, "applied": apply }))
}

/// One topic: its note, memories, artifacts and recent turns.
async fn topic_view(root: &Path, pool: Option<&SqlitePool>, topic: &str) -> Result<Value, String> {
    let slug = ax_memory::project_notes::topic_slug(topic)?;
    let note = ax_memory::project_notes::get(root, &slug)?;
    let arts = artifacts::for_topic(root, &slug);
    let words = slug.replace('-', " ");
    let turns: Vec<Value> = intel::earlier_work(root, &words, 20)
        .map(|w| w.turns.iter().map(turn_json).collect())
        .unwrap_or_default();
    let memories: Vec<Value> = match pool {
        Some(pool) => topic_memories(pool, &words, 30)
            .await
            .into_iter()
            .map(|m| json!({ "id": m.id, "kind": m.kind, "title": m.title }))
            .collect(),
        None => Vec::new(),
    };
    let proposals: Vec<Value> = intel::proposals(root)
        .into_iter()
        .filter(|p| p.topic == slug && p.status == "pending")
        .map(|p| proposal_json(&p))
        .collect();
    Ok(json!({
        "text": format!("Topic {slug}: {} memory(ies), {} artifact(s), {} turn(s){}.", memories.len(), arts.len(), turns.len(), if note.is_some() { ", a note" } else { "" }),
        "topic": slug,
        "note": note,
        "memories": memories,
        "artifacts": arts.iter().map(meta_json).collect::<Vec<_>>(),
        "turns": turns,
        "proposals": proposals,
    }))
}

/// Every topic ax knows: the note topics, the artifact topics and the topics
/// of proposals, with what each holds.
fn overview(root: &Path) -> Value {
    let notes = ax_memory::project_notes::list(root);
    let arts = artifacts::list(root);
    let props = intel::proposals(root);
    let mut topics: std::collections::BTreeMap<String, Value> = Default::default();
    for n in &notes {
        topics.insert(
            n.topic.clone(),
            json!({ "topic": n.topic, "description": n.description, "updated": n.updated, "hasNote": true, "artifacts": 0, "pending": 0 }),
        );
    }
    let blank = |t: &str| json!({ "topic": t, "description": "", "updated": "", "hasNote": false, "artifacts": 0, "pending": 0 });
    for a in arts.iter().filter(|a| !a.topic.is_empty()) {
        let e = topics
            .entry(a.topic.clone())
            .or_insert_with(|| blank(&a.topic));
        e["artifacts"] = json!(e["artifacts"].as_u64().unwrap_or(0) + 1);
        if e["updated"].as_str().unwrap_or("") < a.updated.get(..10).unwrap_or("") {
            e["updated"] = json!(a.updated.get(..10).unwrap_or(""));
        }
    }
    for p in props
        .iter()
        .filter(|p| !p.topic.is_empty() && p.status == "pending")
    {
        let e = topics
            .entry(p.topic.clone())
            .or_insert_with(|| blank(&p.topic));
        e["pending"] = json!(e["pending"].as_u64().unwrap_or(0) + 1);
    }
    let mut list: Vec<Value> = topics.into_values().collect();
    list.sort_by(|a, b| {
        b["updated"]
            .as_str()
            .unwrap_or("")
            .cmp(a["updated"].as_str().unwrap_or(""))
            .then(a["topic"].as_str().cmp(&b["topic"].as_str()))
    });
    let pending = props.iter().filter(|p| p.status == "pending").count();
    let turns = intel::recent_turns(root).len();
    json!({
        "text": format!("{} topic(s), {} artifact(s), {} recent turn(s), {} pending proposal(s).", list.len(), arts.len(), turns, pending),
        "topics": list,
        "counts": { "topics": topics_len(&notes, &arts), "artifacts": arts.len(), "turns": turns, "pending": pending },
        "folders": { "notes": ax_memory::project_notes::NOTES_DIR, "artifacts": artifacts::ARTIFACTS_DIR, "intel": intel::INTEL_DIR },
    })
}

fn topics_len(
    notes: &[ax_memory::project_notes::ProjectNote],
    arts: &[artifacts::ArtifactMeta],
) -> usize {
    let mut all: std::collections::BTreeSet<&str> =
        notes.iter().map(|n| n.topic.as_str()).collect();
    all.extend(
        arts.iter()
            .filter(|a| !a.topic.is_empty())
            .map(|a| a.topic.as_str()),
    );
    all.len()
}

/// `ax_intel`: the project intelligence of the project at `root`. `pool` is
/// its database (memories); without it, memory actions are refused.
pub async fn intel_call(
    root: &Path,
    pool: Option<&SqlitePool>,
    params: &Value,
) -> Result<Value, String> {
    let id = text(params, "id");
    let need_pool = || pool.ok_or_else(|| "this action needs the project database".to_string());
    match params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("overview")
    {
        "overview" => Ok(overview(root)),
        "scan_sessions" => {
            let vendor = text(params, "vendor");
            let vendors = if vendor.is_empty() || vendor == "all" {
                Vec::new()
            } else {
                vec![ax_usage::chat_sources::Vendor::parse(&vendor)
                    .ok_or_else(|| format!("unknown vendor {vendor}"))?]
            };
            let flag = |k: &str| params.get(k).and_then(Value::as_bool).unwrap_or(false);
            let opts = crate::state_scan::ScanOptions {
                vendors,
                dry_run: flag("dryRun"),
                force: flag("force"),
                import_turns: flag("importTurns"),
            };
            let report = crate::state_scan::scan(root, pool, None, &opts).await?;
            let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
            value["text"] = json!(report.text());
            Ok(value)
        }
        "topic" => {
            let topic = text(params, "topic");
            if topic.trim().is_empty() {
                return Err("give topic".into());
            }
            topic_view(root, pool, &topic).await
        }
        "turns" => {
            let (limit, offset) = page(params);
            let query = text(params, "query");
            let all = intel::all_turns(root);
            let all: Vec<intel::TurnDigest> = if query.trim().is_empty() {
                all
            } else {
                let q = query.to_lowercase();
                all.into_iter()
                    .filter(|d| {
                        format!("{} {} {}", d.request, d.summary, d.model_summary)
                            .to_lowercase()
                            .contains(&q)
                    })
                    .collect()
            };
            let total = all.len();
            let rows: Vec<Value> = all.iter().skip(offset).take(limit).map(turn_json).collect();
            let listing: Vec<String> = all
                .iter()
                .skip(offset)
                .take(limit)
                .map(|d| format!("- {} {}: {}", d.turn_id, d.session_id, if d.model_summary.is_empty() { &d.summary } else { &d.model_summary }))
                .collect();
            Ok(json!({
                "text": if listing.is_empty() { "No turns kept yet.".to_string() } else { listing.join("\n") },
                "total": total,
                "nextOffset": (offset + rows.len() < total).then_some(offset + rows.len()),
                "turns": rows,
            }))
        }
        "earlier_work" => {
            let prompt = text(params, "prompt");
            let Some(work) = intel::earlier_work(root, &prompt, 4) else {
                return Ok(json!({ "text": "Nothing earlier matches this prompt.", "block": "" }));
            };
            let decisions = match pool {
                Some(pool) => topic_memories(pool, &work.topic.replace('-', " "), 3).await,
                None => Vec::new(),
            };
            let block = intel::format_earlier_work(&work, &decisions, intel::EARLIER_WORK_BUDGET_CHARS);
            Ok(json!({ "text": block, "block": block, "work": work }))
        }
        "resume" => {
            // One session: its last turns in full, to go on where it stopped.
            let of = text(params, "sessionId");
            if !of.trim().is_empty() {
                let turns = params.get("limit").and_then(Value::as_u64).unwrap_or(6).clamp(1, 20) as usize;
                let mut detail = intel::resume_session(root, &of, turns, &crate::tools::read_prompt)?;
                if let Some(pool) = pool {
                    intel::with_whole_outcomes_of(pool, &mut detail).await;
                }
                let block = intel::format_resume_session(&detail, intel::RESUME_SESSION_BUDGET_CHARS);
                return Ok(json!({ "text": block, "block": block, "session": detail }));
            }
            // Where work was left: for the branch named, or the one checked out.
            let named = text(params, "branch");
            let branch = if named.trim().is_empty() {
                intel::current_branch(root).unwrap_or_default()
            } else {
                named.trim().to_string()
            };
            let files = intel::changed_files(root);
            let session = text(params, "session");
            let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(5).clamp(1, 10) as usize;
            let now_ms = intel::now_ms();
            // With a prompt: the sessions about it first, and the feature it names.
            let prompt = text(params, "prompt");
            let Some(mut resume) = intel::resume_for(root, &branch, &files, &session, limit, now_ms, &crate::tools::read_prompt, &prompt)
            else {
                return Ok(json!({ "text": "No earlier session of this project in the last 14 days.", "block": "" }));
            };
            if let Some(pool) = pool {
                intel::with_whole_outcomes(pool, &mut resume).await;
            }
            let block = intel::format_resume(&resume, intel::RESUME_BUDGET_CHARS * 2);
            Ok(json!({ "text": block, "block": block, "resume": resume }))
        }
        "features" => {
            // What each feature took, counted from the kept turns.
            let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 200) as usize;
            let at = root.to_path_buf();
            let (list, coverage) = tokio::task::spawn_blocking(move || intel::features(&at))
                .await
                .map_err(|e| e.to_string())?;
            let block = intel::format_features(&list, &coverage, limit);
            let shown: Vec<&intel::FeatureCount> = list.iter().take(limit).collect();
            Ok(json!({ "text": block, "features": shown, "coverage": coverage, "total": list.len() }))
        }
        "feature" => {
            // One feature in full: where it stands and what it took.
            let name = text(params, "name");
            if name.trim().is_empty() {
                return Err("give name: a branch, a pull request number or a part of a branch name".into());
            }
            let at = root.to_path_buf();
            let mut handoff = tokio::task::spawn_blocking(move || intel::handoff::find_handoff(&at, &name))
                .await
                .map_err(|e| e.to_string())??;
            let decisions = match pool {
                Some(pool) => {
                    intel::with_whole_outcome_of_feature(pool, &mut handoff).await;
                    feature_memories(pool, &handoff, 8).await
                }
                None => Vec::new(),
            };
            let mut block = intel::handoff::format_handoff(&handoff, intel::RESUME_SESSION_BUDGET_CHARS);
            // How it ended, verified: the checks by their exit status.
            if let Some(checks) = intel::actions::feature_checks(root, &handoff.feature, 6) {
                block.push('\n');
                block.push_str(&checks);
                block.push('\n');
            }
            if !decisions.is_empty() {
                block.push_str("\nMemories its turns left:\n");
                for d in &decisions {
                    block.push_str(&format!("- [{}] {} ({})\n", d.kind, d.title, d.id));
                }
            }
            let block = block.trim_end().to_string();
            Ok(json!({ "text": block, "block": block, "feature": handoff, "memories": decisions }))
        }
        "how" => {
            // How a tool was run in this project, from the kept commands.
            let tool = text(params, "tool");
            if tool.trim().is_empty() {
                return Err("give tool: a program such as cargo, npm or git".into());
            }
            let limit = number(params, "limit")?.unwrap_or(12).clamp(1, 50) as usize;
            let at = root.to_path_buf();
            let block = tokio::task::spawn_blocking(move || {
                intel::actions::format_how(&intel::actions::commands(&at), &tool, limit)
            })
            .await
            .map_err(|e| e.to_string())?;
            Ok(json!({ "text": block, "block": block }))
        }
        "fix" => {
            // The command that passed after the same failure.
            let error = text(params, "query");
            if error.trim().is_empty() {
                return Err("give query: the text of the error".into());
            }
            let limit = number(params, "limit")?.unwrap_or(5).clamp(1, 20) as usize;
            let at = root.to_path_buf();
            let block = tokio::task::spawn_blocking(move || {
                intel::actions::format_fix(
                    &intel::actions::commands(&at),
                    &intel::all_turns(&at),
                    &error,
                    limit,
                )
            })
            .await
            .map_err(|e| e.to_string())?;
            Ok(json!({ "text": block, "block": block }))
        }
        "restore" => {
            // What agents replaced in a file. It shows; it never writes.
            let path = text(params, "path");
            if path.trim().is_empty() {
                return Err("give path: a file of the project".into());
            }
            let budget = number(params, "limit")?.unwrap_or(12_000).clamp(2_000, 200_000) as usize;
            let at = root.to_path_buf();
            let block = tokio::task::spawn_blocking(move || {
                intel::actions::format_restore(&at, &intel::actions::edits(&at), &path, budget)
            })
            .await
            .map_err(|e| e.to_string())?;
            Ok(json!({ "text": block, "block": block }))
        }
        "subject" => {
            // What every kept turn and recorded chat holds on the subject a
            // prompt names.
            let prompt = text(params, "prompt");
            if prompt.trim().is_empty() {
                return Err("give prompt: the text that names the subject".into());
            }
            let Some(pool) = pool else {
                return Err("subject needs the project's memory database".into());
            };
            let (subject, chats, _) = crate::tools::subject_and_chats(
                pool,
                root,
                &prompt,
                "",
                ax_memory::intel::now_ms(),
            )
            .await
            .ok_or("the kept turns could not be read")?;
            if subject.is_empty() {
                return Ok(json!({
                    "text": "This prompt names no subject the kept turns or the recorded chats know: no name that few turns hold, that is written as a path or a file name, and that a session worked on in three turns or more.",
                    "subject": [],
                }));
            }
            let now = ax_memory::intel::now_ms();
            let like = match crate::tools::alike_requests(pool, root, &prompt, "", now).await {
                Some(found) => found.for_subject(&chats).await,
                None => Vec::new(),
            };
            let mut history = ax_memory::subject::history_with(pool, &subject, &[], chats)
                .await
                .map_err(|e| e.to_string())?;
            if let Some(history) = history.as_mut() {
                // As the preflight gives it: the sessions that asked something
                // like this prompt first.
                ax_memory::subject::rank_alike(history, &like);
            }
            let block = history
                .as_ref()
                .and_then(|h| {
                    ax_memory::subject::format_page(
                        h,
                        &Default::default(),
                        &|_| false,
                        ax_memory::subject::SUBJECT_BUDGET_CHARS,
                    )
                })
                .map(|(text, _)| text)
                .unwrap_or_default();
            Ok(json!({ "text": block, "block": block, "subject": subject, "history": history }))
        }
        "asked" => {
            // What the person asked before in other chats that reads like a prompt.
            let prompt = text(params, "prompt");
            if prompt.trim().is_empty() {
                return Err("give prompt: the request to find earlier requests like".into());
            }
            let Some(pool) = pool else {
                return Err("asked needs the project's memory database".into());
            };
            let found = crate::tools::alike_requests(
                pool,
                root,
                &prompt,
                "",
                ax_memory::intel::now_ms(),
            )
            .await;
            let Some(found) = found else {
                return Ok(json!({
                    "text": "This prompt gives nothing to look for: it is a reply, or fewer than three of its words are in the kept turns (function words and words most turns hold are not counted).",
                    "asked": [],
                }));
            };
            let items = found.most_alike(&Default::default(), "").await;
            if items.is_empty() {
                return Ok(json!({
                    "text": "No request of another chat reads like this prompt: none shares two words with it that are enough of both.",
                    "asked": [],
                }));
            }
            let block =
                ax_memory::asked::format_asked(&items, ax_memory::asked::ASKED_BUDGET_CHARS);
            Ok(json!({ "text": block, "block": block, "asked": items }))
        }
        "estimate" => {
            // What the features most like a plan took. Counts, not a forecast.
            let plan = text(params, "prompt");
            if plan.trim().is_empty() {
                return Err("give prompt: the text of the plan".into());
            }
            let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(5).clamp(1, 20) as usize;
            let at = root.to_path_buf();
            let estimate = tokio::task::spawn_blocking(move || {
                let records = intel::handoff::handoffs(&at);
                intel::handoff::estimate(&records, &plan, limit)
            })
            .await
            .map_err(|e| e.to_string())?;
            Ok(json!({ "text": intel::handoff::format_estimate(&estimate), "estimate": estimate }))
        }
        "rebuild_prepare" => {
            // The rebuild test: the task and a checkout per arm. ax starts no agent.
            let name = text(params, "name");
            let dir = text(params, "dir");
            if name.trim().is_empty() || dir.trim().is_empty() {
                return Err("give name (the feature) and dir (a new folder for the rebuild)".into());
            }
            let worktrees = params.get("worktrees").and_then(Value::as_bool).unwrap_or(true);
            let (at, dir) = (root.to_path_buf(), root.join(dir.trim()));
            let shown = dir.clone();
            let task = tokio::task::spawn_blocking(move || {
                intel::rebuild::rebuild_prepare(&at, &name, &dir, worktrees)
            })
            .await
            .map_err(|e| e.to_string())??;
            Ok(json!({ "text": intel::rebuild::format_rebuild_task(&task, &shown), "task": task }))
        }
        "rebuild_score" => {
            let dir = text(params, "dir");
            if dir.trim().is_empty() {
                return Err("give dir: the folder ax intel rebuild-prepare made".into());
            }
            let dir = root.join(dir.trim());
            let score = tokio::task::spawn_blocking(move || intel::rebuild::rebuild_score(&dir))
                .await
                .map_err(|e| e.to_string())??;
            Ok(json!({ "text": intel::rebuild::format_rebuild_score(&score), "score": score }))
        }
        "proposals" => {
            let status = text(params, "status");
            let origin = text(params, "origin");
            let all: Vec<Proposal> = intel::proposals(root)
                .into_iter()
                .filter(|p| status.is_empty() || status == "all" || p.status == status)
                .filter(|p| origin.is_empty() || p.origin == origin)
                .collect();
            let (limit, offset) = page(params);
            let total = all.len();
            let rows: Vec<Value> = all.iter().skip(offset).take(limit).map(proposal_json).collect();
            let listing: Vec<String> = all
                .iter()
                .skip(offset)
                .take(limit)
                .map(|p| {
                    let from = if p.source.is_empty() { String::new() } else { format!(" (from {})", p.source) };
                    format!("- {} [{}] {} {}: {}{from}", p.id, p.status, p.kind, p.title, p.body)
                })
                .collect();
            Ok(json!({
                "text": if listing.is_empty() { "No proposals.".to_string() } else { listing.join("\n") },
                "total": total,
                "nextOffset": (offset + rows.len() < total).then_some(offset + rows.len()),
                "proposals": rows,
            }))
        }
        "propose" => {
            let p = Proposal {
                id: String::new(),
                kind: text(params, "kind"),
                title: text(params, "title"),
                body: text(params, "body"),
                trigger: text(params, "trigger"),
                topic: text(params, "topic"),
                turn_id: text(params, "turn"),
                session_id: session_of(params).unwrap_or_default(),
                at_ms: 0,
                status: "pending".into(),
                memory_id: String::new(),
                origin: "agent".into(),
                source: String::new(),
            };
            match intel::propose(root, p)? {
                Proposed::Added(p) => Ok(json!({ "text": format!("Proposed {} \"{}\".", p.id, p.title), "proposal": proposal_json(&p), "duplicate": false })),
                Proposed::Duplicate(p) => Ok(json!({ "text": format!("Already proposed as {} ({}).", p.id, p.status), "proposal": proposal_json(&p), "duplicate": true })),
            }
        }
        "accept" => {
            let pool = need_pool()?;
            let p = intel::proposals(root)
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| format!("no proposal {id}"))?;
            if p.status != "pending" {
                return Err(format!("proposal {id} is already {}", p.status));
            }
            accept(root, pool, &p).await
        }
        "dismiss" => {
            let p = intel::settle(root, &id, "dismissed", "")?;
            Ok(json!({ "text": format!("Dismissed {}.", p.id), "proposal": proposal_json(&p) }))
        }
        "edit" => {
            let p = intel::edit_proposal(
                root,
                &id,
                opt_text(params, "title").as_deref(),
                opt_text(params, "body").as_deref(),
                opt_text(params, "trigger").as_deref(),
                opt_text(params, "topic").as_deref(),
            )?;
            Ok(json!({ "text": format!("Changed {}.", p.id), "proposal": proposal_json(&p) }))
        }
        "promote" => {
            // The durable lines of a turn (or only the approved specs, rules and
            // vault decisions) into the topic notes, each with its source.
            let turn_id = text(params, "turn");
            let turn = if turn_id.trim().is_empty() {
                None
            } else {
                crate::topic_promote::TurnRef::kept(root, &turn_id)
            };
            let report = crate::topic_promote::promote(root, pool, turn.as_ref()).await;
            Ok(json!({ "text": report.text(), "report": report }))
        }
        "dedupe" => {
            let apply = params.get("apply").and_then(Value::as_bool).unwrap_or(false);
            dedupe_vault(need_pool()?, apply).await
        }
        // F-021: the VS Code Copilot memory tool's files become pending
        // proposals; the files themselves are only read.
        "import_host" => {
            let from = params
                .get("from")
                .and_then(Value::as_str)
                .unwrap_or(ax_memory::host_memory::VSCODE_COPILOT);
            if from != ax_memory::host_memory::VSCODE_COPILOT {
                return Err(format!(
                    "unknown host {from}: only {} is read",
                    ax_memory::host_memory::VSCODE_COPILOT
                ));
            }
            let home = ax_utils::paths::home_dir().ok_or("no home folder")?;
            let dirs = opt_text(params, "dir").map(|d| vec![std::path::PathBuf::from(d)]);
            let dry_run = params.get("dryRun").and_then(Value::as_bool) == Some(true)
                || params.get("dry_run").and_then(Value::as_bool) == Some(true);
            let report =
                ax_memory::host_memory::import_vscode_memories(root, &home, dirs, dry_run)?;
            let text = if report.dirs.is_empty() {
                "No VS Code Copilot memory folder on this computer.".to_string()
            } else if dry_run {
                format!(
                    "Would propose {} memories ({} already proposed, {} skipped). Nothing was written.",
                    report.added, report.duplicates, report.skipped
                )
            } else {
                format!(
                    "Proposed {} memories ({} already proposed, {} skipped). Accept or dismiss them with ax_intel proposals; the VS Code files are unchanged.",
                    report.added, report.duplicates, report.skipped
                )
            };
            let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
            out["text"] = json!(text);
            Ok(out)
        }
        other => Err(format!(
            "unknown action {other}: overview, topic, turns, earlier_work, resume, proposals, propose, accept, dismiss, edit, dedupe or import_host"
        )),
    }
}

/// Writes the answer model's summary and proposals for the newest kept turns
/// that have none yet (at most `limit`, from the last day). One summarizer
/// runs at a time per project; a second one returns at once. Returns how many
/// turns were summarized.
pub fn summarize_pending(root: &Path, limit: usize) -> Result<usize, String> {
    use ax_neural::semantic::answer_model;
    if answer_model::available().is_none() {
        return Ok(0);
    }
    let dir = intel::intel_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let lock = dir.join("summarize.lock");
    let stale = std::fs::metadata(&lock)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_secs() > 15 * 60);
    if stale {
        let _ = std::fs::remove_file(&lock);
    }
    if std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock)
        .is_err()
    {
        return Ok(0);
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let day_ago = now_ms - 24 * 3600 * 1000;
    let todo: Vec<intel::TurnDigest> = intel::recent_turns(root)
        .into_iter()
        .filter(|d| d.model_summary.is_empty() && d.at_ms >= day_ago)
        .take(limit)
        .collect();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut done = 0;
    for d in todo {
        let mut reply = String::new();
        let result = answer_model::generate_blocking(
            intel::SUMMARY_SYSTEM_PROMPT,
            &answer_model::user_block(&intel::model_prompt(&d)),
            260,
            &mut |piece| reply.push_str(piece),
            &stop,
        );
        if let Err(error) = result {
            tracing::warn!("turn summary not written: {error}");
            break;
        }
        let (summary, memories) = intel::parse_model_reply(&reply);
        if !summary.is_empty() {
            intel::record_model_summary(root, &d.session_id, &d.turn_id, &summary)?;
            done += 1;
        }
        for mut m in memories {
            m.turn_id = d.turn_id.clone();
            m.session_id = d.session_id.clone();
            let _ = intel::propose(root, m);
        }
    }
    let _ = std::fs::remove_file(&lock);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_actions_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let created = artifact_call(
            root,
            &json!({"action":"create","title":"Release plan","kind":"plan","topic":"release","body":"1. Tag\n","session":"s-1"}),
        )
        .unwrap();
        assert_eq!(created["artifact"]["slug"], "release-plan");
        let updated = artifact_call(
            root,
            &json!({"action":"update","slug":"release-plan","body":"1. Tag\n2. Publish\n","note":"publish"}),
        )
        .unwrap();
        assert_eq!(updated["artifact"]["latest"], 2);
        let diff = artifact_call(root, &json!({"action":"diff","slug":"release-plan"})).unwrap();
        assert!(diff["diff"].as_str().unwrap().contains("+2. Publish"));
        let listed = artifact_call(root, &json!({"action":"list","limit":1})).unwrap();
        assert_eq!(listed["total"], 1);
        assert_eq!(listed["nextOffset"], Value::Null);
        let got = artifact_call(
            root,
            &json!({"action":"get","slug":"release-plan","version":"v1"}),
        )
        .unwrap();
        assert_eq!(got["body"], "1. Tag\n");
        let restored = artifact_call(
            root,
            &json!({"action":"restore","slug":"release-plan","version":1}),
        )
        .unwrap();
        assert_eq!(restored["artifact"]["latest"], 3);
        assert!(artifact_call(root, &json!({"action":"get"})).is_err());
        assert!(artifact_call(root, &json!({"action":"nope"})).is_err());
    }

    #[test]
    fn artifact_attachments_by_path_and_base64_are_listed_and_fetched() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("shot.png"), b"PNG").unwrap();
        let created = artifact_call(
            root,
            &json!({"action":"create","title":"Visual proof","body":"# Proof","attachments":[
                {"path":"shot.png"},
                {"name":"sheet.html","dataBase64": base64::engine::general_purpose::STANDARD.encode("<p>x</p>")}
            ]}),
        )
        .unwrap();
        let v1 = &created["artifact"]["versions"][0]["attachments"];
        assert_eq!(v1.as_array().unwrap().len(), 2);
        let listed = artifact_call(root, &json!({"action":"list"})).unwrap();
        assert!(
            listed["text"].as_str().unwrap().contains("2 attachment(s)"),
            "{listed}"
        );
        let got = artifact_call(root, &json!({"action":"get","slug":"visual-proof"})).unwrap();
        assert!(
            got["text"]
                .as_str()
                .unwrap()
                .contains("shot.png (image/png, 3 bytes"),
            "{got}"
        );
        let fetched = artifact_call(
            root,
            &json!({"action":"attachment","slug":"visual-proof","name":"sheet.html","base64":true}),
        )
        .unwrap();
        assert_eq!(fetched["attachment"]["mime"], "text/html");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(fetched["dataBase64"].as_str().unwrap())
            .unwrap();
        assert_eq!(bytes, b"<p>x</p>");
        // Only the attachments change: the text stays.
        let updated = artifact_call(
            root,
            &json!({"action":"update","slug":"visual-proof","removeAttachments":["sheet.html"]}),
        )
        .unwrap();
        assert_eq!(updated["artifact"]["latest"], 2);
        let got = artifact_call(root, &json!({"action":"get","slug":"visual-proof"})).unwrap();
        assert_eq!(got["body"], "# Proof");
        assert_eq!(got["attachments"].as_array().unwrap().len(), 1);
        // Delete leaves a folder made by hand.
        let assets = root.join(".ax/artifacts/visual-proof/assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("a.png"), b"x").unwrap();
        let gone = artifact_call(root, &json!({"action":"delete","slug":"visual-proof"})).unwrap();
        assert_eq!(gone["kept"], json!(["assets"]));
        assert!(assets.join("a.png").is_file());
    }

    #[test]
    fn a_path_attachment_is_recognised_for_the_remote_refusal() {
        assert!(attachments_name_paths(
            &json!({"attachments":[{"path":"/etc/hosts"}]})
        ));
        assert!(attachments_name_paths(
            &json!({"attachments":["/etc/hosts"]})
        ));
        assert!(!attachments_name_paths(
            &json!({"attachments":[{"name":"a","dataBase64":"eA=="}]})
        ));
        assert!(!attachments_name_paths(&json!({"action":"list"})));
    }

    #[tokio::test]
    async fn accept_saves_or_merges_and_dedupe_keeps_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let root = dir.path();
        let pool = ax.db_pool();
        let propose = |title: &str, trigger: &str| json!({"action":"propose","kind":"decision","title":title,"body":"Collect the work of a batch in one pull request.","trigger":trigger,"topic":"pr flow"});
        let p = intel_call(root, Some(pool), &propose("One batch PR", "batch-pr"))
            .await
            .unwrap();
        let id = p["proposal"]["id"].as_str().unwrap().to_string();
        let saved = intel_call(root, Some(pool), &json!({"action":"accept","id":id}))
            .await
            .unwrap();
        assert_eq!(saved["merged"], false);
        let memory = saved["memoryId"].as_str().unwrap().to_string();
        assert!(ax_memory::cues_for(pool, &memory)
            .await
            .unwrap()
            .contains(&"batch-pr".to_string()));
        let note = ax_memory::project_notes::get(root, "pr-flow")
            .unwrap()
            .unwrap();
        assert!(note.body.contains("One batch PR"), "{}", note.body);
        // A second proposal with the same title, and another trigger, merges into that memory.
        ax_memory::intel::settle(root, &id, "dismissed", "").unwrap();
        let q = intel_call(root, Some(pool), &propose("One batch PR", "single-pr"))
            .await
            .unwrap();
        let qid = q["proposal"]["id"].as_str().unwrap().to_string();
        let merged = intel_call(root, Some(pool), &json!({"action":"accept","id":qid}))
            .await
            .unwrap();
        assert_eq!(merged["merged"], true);
        assert_eq!(merged["memoryId"], memory.as_str());
        assert!(ax_memory::cues_for(pool, &memory)
            .await
            .unwrap()
            .contains(&"single-pr".to_string()));

        // Two vault memories with the same title: dedupe lists, then merges.
        for body in ["Use tabs.", "Use tabs, always."] {
            ax_memory::remember(
                pool,
                ax_memory::RememberInput {
                    title: "Indent style".into(),
                    body: body.into(),
                    kind: Some("convention".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        let listed = intel_call(root, Some(pool), &json!({"action":"dedupe"}))
            .await
            .unwrap();
        assert_eq!(listed["groups"].as_array().unwrap().len(), 1);
        let applied = intel_call(root, Some(pool), &json!({"action":"dedupe","apply":true}))
            .await
            .unwrap();
        let off = applied["groups"][0]["merged"][0]["id"].as_str().unwrap();
        assert!(!ax_memory::get(pool, off).await.unwrap().unwrap().enabled);
        let again = intel_call(root, Some(pool), &json!({"action":"dedupe"}))
            .await
            .unwrap();
        assert_eq!(again["groups"].as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn intel_overview_turns_and_proposals_without_a_database() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        ax_memory::project_notes::set(root, "release", "- 2026-12-12: tag first", "How we ship")
            .unwrap();
        intel::record_turn(
            root,
            intel::TurnEnd {
                turn_id: "t1".into(),
                session_id: "s-1".into(),
                request: "Fix the release script".into(),
                outcome: "Fixed.".into(),
                ..intel::TurnEnd::default()
            },
        )
        .unwrap();
        let o = intel_call(root, None, &json!({})).await.unwrap();
        assert_eq!(o["topics"][0]["topic"], "release");
        let t = intel_call(root, None, &json!({"action":"turns"}))
            .await
            .unwrap();
        assert_eq!(t["total"], 1);
        let p = intel_call(
            root,
            None,
            &json!({"action":"propose","kind":"decision","title":"Tag first","body":"Tag before publishing.","trigger":"tag-first","topic":"release"}),
        )
        .await
        .unwrap();
        assert_eq!(p["duplicate"], false);
        let again = intel_call(
            root,
            None,
            &json!({"action":"propose","title":"Other words","body":"x y z","trigger":"tag-first"}),
        )
        .await
        .unwrap();
        assert_eq!(again["duplicate"], true);
        let id = p["proposal"]["id"].as_str().unwrap();
        assert!(intel_call(root, None, &json!({"action":"accept","id":id}))
            .await
            .is_err());
        let topic = intel_call(root, None, &json!({"action":"topic","topic":"release"}))
            .await
            .unwrap();
        assert_eq!(topic["proposals"].as_array().unwrap().len(), 1);
        assert_eq!(topic["turns"].as_array().unwrap().len(), 1);
        intel_call(root, None, &json!({"action":"dismiss","id":id}))
            .await
            .unwrap();
        let pending = intel_call(
            root,
            None,
            &json!({"action":"proposals","status":"pending"}),
        )
        .await
        .unwrap();
        assert_eq!(pending["total"], 0);
        let block = intel_call(
            root,
            None,
            &json!({"action":"earlier_work","prompt":"release script"}),
        )
        .await
        .unwrap();
        assert!(block["block"]
            .as_str()
            .unwrap()
            .starts_with("Earlier work on release:"));
    }
}

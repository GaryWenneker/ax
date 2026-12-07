//! Durable memories as a source (P06.A, decision 3).
//!
//! Reads the project `ax.db` only:
//! - `memories`: `id`, `kind`, `title`, `body`, `tags` (JSON array),
//!   `source`, `status`, `enabled`, `trust_level`, `instruction_like`,
//!   `author`, `created_at`, `updated_at`;
//! - `memory_links`: `to_id` of rows `from_id = <memory>` with
//!   `kind = 'supersedes'` (a `revoked_supersedes` link is not a
//!   supersession);
//! - `memory_anchors`: any row of the memory with `stale` or `orphan` set;
//! - `memory_tombstones`: a purged id is never served, even if a row with
//!   that id is still present.
//!
//! **Eligible kinds:** decision, architecture (as `architecture_decision`),
//! convention, lesson, bug_fix, policy. Recall-only kinds (turn, doc,
//! graph_diff, activity, file_change) and every other kind (note, git, ...)
//! are not sources.
//!
//! **Authority:**
//! - `rejected`, `noise` or `foreign` status: [`Authority::Rejected`];
//! - `active`, trusted (the stored `trust_level` is `trusted` *and*
//!   [`ax_memory::provenance::trust_level_for`] of its source and kind says
//!   `trusted`) and not instruction-like: [`Authority::Authoritative`];
//! - anything else (a `candidate`, an untrusted origin, instruction-like
//!   text, an unknown status): [`Authority::Unverified`].
//!
//! A memory is instruction-like when its stored `instruction_like` flag is
//! set or [`crate::engine::classify::instruction_like`] (the ax-memory
//! detector, widened for derived knowledge) flags its text now (fail
//! closed).
//!
//! **Revision:** [`revision_hash`] over the id, kind, title, body, source,
//! status, enabled, trust level, instruction-like flag, author, tags, the
//! sorted `supersedes` list and the stale-anchor flag, so disabling,
//! rejecting, retagging, superseding or anchoring a memory is a new
//! revision even when `updated_at` did not move.
//!
//! **Paging:** `(updated_at, id)` strictly after the cursor, compared as a
//! tuple, so rows sharing a millisecond are never skipped.

use ax_memory::provenance::trust_level_for;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};

use crate::canonical::revision_hash;
use crate::engine::classify::instruction_like as is_instruction_like;
use crate::error::Result;
use crate::model::{KnowledgeType, SourceKind};
use crate::sources::adapters::{flag, page_of, sql_limit, titled_statement, SourceOptions};
use crate::sources::{Authority, BoxFuture, Cursor, Page, Source, SourceRecord, SourceScope};

/// Memory kinds that are sources, as stored in `memories.kind`.
pub const MEMORY_SOURCE_KINDS: &[&str] = &[
    "decision",
    "architecture",
    "convention",
    "lesson",
    "bug_fix",
    "policy",
];

/// The rows of every eligible kind, purged ids excluded, with the computed
/// supersedes list and stale-anchor flag. Kept as one subquery so the paged
/// and the full reads see exactly the same rows.
macro_rules! memory_rows {
    () => {
        "SELECT * FROM (
           SELECT m.id AS id, m.kind AS kind, m.title AS title, m.body AS body,
                  m.tags AS tags, m.source AS source, m.status AS status,
                  m.enabled AS enabled, m.trust_level AS trust_level,
                  m.instruction_like AS instruction_like, m.author AS author,
                  m.created_at AS created_at, m.updated_at AS updated_at,
                  (SELECT json_group_array(l.to_id) FROM memory_links l
                    WHERE l.from_id = m.id AND l.kind = 'supersedes') AS supersedes_json,
                  EXISTS (SELECT 1 FROM memory_anchors a
                           WHERE a.memory_id = m.id AND (a.stale != 0 OR a.orphan != 0))
                    AS anchors_stale
             FROM memories m
            WHERE m.kind IN ('decision', 'architecture', 'convention', 'lesson', 'bug_fix', 'policy')
              AND NOT EXISTS (SELECT 1 FROM memory_tombstones t WHERE t.memory_id = m.id)
         )"
    };
}

const PAGE_FROM_START: &str = concat!(memory_rows!(), " ORDER BY updated_at, id LIMIT ?1");
const PAGE_AFTER: &str = concat!(
    memory_rows!(),
    " WHERE updated_at > ?1 OR (updated_at = ?1 AND id > ?2) ORDER BY updated_at, id LIMIT ?3"
);
const EVERY_ROW: &str = concat!(memory_rows!(), " ORDER BY id");

/// Read-only adapter over the project's durable memories.
#[derive(Debug, Clone)]
pub struct MemorySource {
    pool: SqlitePool,
    options: SourceOptions,
}

impl MemorySource {
    /// An adapter over the project `ax.db` pool.
    pub fn new(pool: SqlitePool, options: SourceOptions) -> Self {
        Self { pool, options }
    }

    async fn read_page(&self, cursor: Option<&Cursor>, limit: usize) -> Result<Page> {
        let rows = self.options.page_rows(limit);
        let fetch = sql_limit(rows.saturating_add(1));
        let found = match cursor {
            None => {
                sqlx::query(PAGE_FROM_START)
                    .bind(fetch)
                    .fetch_all(&self.pool)
                    .await?
            }
            Some(cursor) => {
                sqlx::query(PAGE_AFTER)
                    .bind(cursor.updated_at_ms)
                    .bind(&cursor.id)
                    .bind(fetch)
                    .fetch_all(&self.pool)
                    .await?
            }
        };
        let records = found
            .iter()
            .map(memory_record)
            .collect::<Result<Vec<_>>>()?;
        Ok(page_of(records, rows))
    }

    async fn read_revisions(&self) -> Result<Vec<(String, String)>> {
        let found = sqlx::query(EVERY_ROW).fetch_all(&self.pool).await?;
        found
            .iter()
            .map(|row| memory_record(row).map(|record| (record.id, record.revision)))
            .collect()
    }
}

impl Source for MemorySource {
    fn kind(&self) -> SourceKind {
        SourceKind::Memory
    }

    fn page<'a>(&'a self, cursor: Option<&'a Cursor>, limit: usize) -> BoxFuture<'a, Result<Page>> {
        Box::pin(self.read_page(cursor, limit))
    }

    fn revisions(&self) -> BoxFuture<'_, Result<Vec<(String, String)>>> {
        Box::pin(self.read_revisions())
    }
}

/// The knowledge type of a memory kind, `None` for a kind that is not a
/// source.
pub fn knowledge_type_for(kind: &str) -> Option<KnowledgeType> {
    match kind {
        "decision" => Some(KnowledgeType::Decision),
        "architecture" => Some(KnowledgeType::ArchitectureDecision),
        "convention" => Some(KnowledgeType::Convention),
        "lesson" => Some(KnowledgeType::Lesson),
        "bug_fix" => Some(KnowledgeType::BugFix),
        "policy" => Some(KnowledgeType::Policy),
        _ => None,
    }
}

/// The authority of a memory (decision 3; see the module documentation).
pub fn memory_authority(
    status: &str,
    trust_level: &str,
    source: &str,
    kind: &str,
    instruction_like: bool,
) -> Authority {
    let trusted = trust_level.trim().eq_ignore_ascii_case("trusted")
        && trust_level_for(source, kind) == "trusted";
    match status.trim() {
        "rejected" | "noise" | "foreign" => Authority::Rejected,
        "active" if trusted && !instruction_like => Authority::Authoritative,
        _ => Authority::Unverified,
    }
}

fn memory_record(row: &SqliteRow) -> Result<SourceRecord> {
    let id: String = row.try_get("id")?;
    let kind: String = row.try_get("kind")?;
    let title: String = row.try_get("title")?;
    let body: String = row.try_get("body")?;
    let tags_json: String = row.try_get("tags")?;
    let source: String = row.try_get("source")?;
    let status: String = row.try_get("status")?;
    let enabled = row.try_get::<i64, _>("enabled")? != 0;
    let trust_level: String = row.try_get("trust_level")?;
    let stored_instruction_like = row.try_get::<i64, _>("instruction_like")? != 0;
    let author: String = row.try_get("author")?;
    let created_at_ms: i64 = row.try_get("created_at")?;
    let updated_at_ms: i64 = row.try_get("updated_at")?;
    let supersedes_json: Option<String> = row.try_get("supersedes_json")?;
    let anchors_stale = row.try_get::<i64, _>("anchors_stale")? != 0;

    // Unreadable tags fail closed: the memory is treated as private.
    let parsed_tags = serde_json::from_str::<Vec<String>>(&tags_json);
    let tags_unreadable = parsed_tags.is_err();
    let tags = parsed_tags.unwrap_or_default();

    let mut supersedes: Vec<String> = supersedes_json
        .as_deref()
        .map(serde_json::from_str::<Vec<String>>)
        .transpose()?
        .unwrap_or_default();
    supersedes.sort();
    supersedes.dedup();

    let statement = titled_statement(&title, &body);
    let instruction_like =
        stored_instruction_like || is_instruction_like(&title) || is_instruction_like(&body);
    let authority = memory_authority(&status, &trust_level, &source, &kind, instruction_like);
    // The query selects eligible kinds only; anything else is refused
    // rather than guessed.
    let knowledge_type = knowledge_type_for(&kind).ok_or_else(|| {
        crate::error::KnowledgeError::Storage(format!("memory {id} has a non-source kind {kind}"))
    })?;

    let owner = Some(author.trim().to_string()).filter(|author| !author.is_empty());
    let mut scope = SourceScope::from_tags(&tags, owner.clone());
    if tags_unreadable {
        scope.private = true;
        scope.training_permitted = false;
    }

    let tags_text = serde_json::to_string(&tags)?;
    let supersedes_text = supersedes.join("\n");
    let revision = revision_hash(&[
        ("id", &id),
        ("kind", &kind),
        ("title", &title),
        ("body", &body),
        ("source", &source),
        ("status", &status),
        ("enabled", flag(enabled)),
        ("trust_level", &trust_level),
        ("instruction_like", flag(instruction_like)),
        ("author", &author),
        ("tags", &tags_text),
        ("tags_unreadable", flag(tags_unreadable)),
        ("supersedes", &supersedes_text),
        ("anchors_stale", flag(anchors_stale)),
    ]);

    Ok(SourceRecord {
        kind: SourceKind::Memory,
        id,
        revision,
        statement,
        knowledge_type,
        authority,
        tags,
        author: owner,
        created_at_ms,
        updated_at_ms,
        enabled,
        supersedes,
        anchors_stale,
        instruction_like,
        scope,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authority_follows_status_trust_and_instruction_text() {
        let active = |trust: &str, source: &str, instruction_like: bool| {
            memory_authority("active", trust, source, "decision", instruction_like)
        };
        assert_eq!(active("trusted", "manual", false), Authority::Authoritative);
        assert_eq!(active("untrusted", "manual", false), Authority::Unverified);
        assert_eq!(active("trusted", "import", false), Authority::Unverified);
        assert_eq!(active("trusted", "manual", true), Authority::Unverified);
        for status in ["rejected", "noise", "foreign"] {
            assert_eq!(
                memory_authority(status, "trusted", "manual", "decision", false),
                Authority::Rejected
            );
        }
        assert_eq!(
            memory_authority("candidate", "trusted", "manual", "decision", false),
            Authority::Unverified
        );
        assert_eq!(
            memory_authority("mystery", "trusted", "manual", "decision", false),
            Authority::Unverified
        );
    }

    #[test]
    fn only_durable_kinds_are_sources() {
        for kind in MEMORY_SOURCE_KINDS {
            assert!(knowledge_type_for(kind).is_some(), "{kind}");
        }
        assert_eq!(
            knowledge_type_for("architecture"),
            Some(KnowledgeType::ArchitectureDecision)
        );
        for kind in ax_memory::types::RECALL_ONLY_KINDS {
            assert!(knowledge_type_for(kind).is_none(), "{kind}");
        }
        assert!(knowledge_type_for("note").is_none());
    }
}

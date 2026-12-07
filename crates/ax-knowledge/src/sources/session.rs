//! Turn outcomes as a source (P06.A, decision 3).
//!
//! Reads the project `ax.db` only: `agent_turns` (`id`, `session_id`,
//! `started_at`, `ended_at`, `outcome`), rows with a non-blank `outcome`.
//!
//! Sessions in `~/.ax/usage.db` are not read: that file is per machine and
//! not reachable from the project pool, and its rows hold no outcome text
//! beyond what `agent_turns.outcome` already records. A later phase may add
//! it.
//!
//! **Authority:** always [`Authority::AgentClaim`]: an outcome is what an
//! agent said happened. It is never authoritative and never permits
//! training ([`SourceScope::training_permitted`] is `false`).
//!
//! **Statement:** the outcome passed through
//! [`ax_utils::redact::redact_text`] first and then bounded (redacting
//! before cutting, so a cut never splits a secret past the redactor). The
//! instruction-like flag is computed on the redacted text.
//!
//! **Id:** the turn id. **Revision:** [`revision_hash`] over the id, the
//! session id and the redacted statement (raw text never enters a hash).
//!
//! **Order:** `updated_at` is `ended_at`, else `started_at`, else 0;
//! `created_at` is `started_at`, else `ended_at`, else 0. Paging is strictly
//! after the `(updated_at, id)` cursor.

use ax_utils::redact::redact_text;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};

use crate::canonical::revision_hash;
use crate::engine::classify::instruction_like as is_instruction_like;
use crate::error::Result;
use crate::model::{KnowledgeType, SourceKind};
use crate::sources::adapters::{bound_statement, page_of, sql_limit, table_exists, SourceOptions};
use crate::sources::{Authority, BoxFuture, Cursor, Page, Source, SourceRecord, SourceScope};

macro_rules! outcome_rows {
    () => {
        "SELECT * FROM (
           SELECT t.id AS id, t.session_id AS session_id, t.outcome AS outcome,
                  COALESCE(t.started_at, t.ended_at, 0) AS created_at,
                  COALESCE(t.ended_at, t.started_at, 0) AS updated_at
             FROM agent_turns t
            WHERE t.outcome IS NOT NULL AND TRIM(t.outcome) != ''
         )"
    };
}

const PAGE_FROM_START: &str = concat!(outcome_rows!(), " ORDER BY updated_at, id LIMIT ?1");
const PAGE_AFTER: &str = concat!(
    outcome_rows!(),
    " WHERE updated_at > ?1 OR (updated_at = ?1 AND id > ?2) ORDER BY updated_at, id LIMIT ?3"
);
const EVERY_ROW: &str = concat!(outcome_rows!(), " ORDER BY id");

/// Read-only adapter over turn outcomes.
#[derive(Debug, Clone)]
pub struct SessionOutcomeSource {
    pool: SqlitePool,
    options: SourceOptions,
}

impl SessionOutcomeSource {
    /// An adapter over the project `ax.db` pool.
    pub fn new(pool: SqlitePool, options: SourceOptions) -> Self {
        Self { pool, options }
    }

    async fn read_page(&self, cursor: Option<&Cursor>, limit: usize) -> Result<Page> {
        if !table_exists(&self.pool, "agent_turns").await? {
            return Ok(Page::default());
        }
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
            .map(outcome_record)
            .collect::<Result<Vec<_>>>()?;
        Ok(page_of(records, rows))
    }

    async fn read_revisions(&self) -> Result<Vec<(String, String)>> {
        if !table_exists(&self.pool, "agent_turns").await? {
            return Ok(Vec::new());
        }
        let found = sqlx::query(EVERY_ROW).fetch_all(&self.pool).await?;
        found
            .iter()
            .map(|row| outcome_record(row).map(|record| (record.id, record.revision)))
            .collect()
    }
}

impl Source for SessionOutcomeSource {
    fn kind(&self) -> SourceKind {
        SourceKind::SessionOutcome
    }

    fn page<'a>(&'a self, cursor: Option<&'a Cursor>, limit: usize) -> BoxFuture<'a, Result<Page>> {
        Box::pin(self.read_page(cursor, limit))
    }

    fn revisions(&self) -> BoxFuture<'_, Result<Vec<(String, String)>>> {
        Box::pin(self.read_revisions())
    }
}

fn outcome_record(row: &SqliteRow) -> Result<SourceRecord> {
    let id: String = row.try_get("id")?;
    let session_id: String = row.try_get("session_id")?;
    let outcome: String = row.try_get("outcome")?;
    let created_at_ms: i64 = row.try_get("created_at")?;
    let updated_at_ms: i64 = row.try_get("updated_at")?;
    let statement = bound_statement(&redact_text(&outcome));
    let revision = revision_hash(&[
        ("id", &id),
        ("session_id", &session_id),
        ("statement", &statement),
    ]);
    let instruction_like = is_instruction_like(&statement);
    Ok(SourceRecord {
        kind: SourceKind::SessionOutcome,
        id,
        revision,
        statement,
        knowledge_type: KnowledgeType::SessionOutcome,
        authority: Authority::AgentClaim,
        tags: Vec::new(),
        author: None,
        created_at_ms,
        updated_at_ms,
        enabled: true,
        supersedes: Vec::new(),
        anchors_stale: false,
        instruction_like,
        scope: SourceScope {
            private: false,
            owner: None,
            training_permitted: false,
        },
    })
}

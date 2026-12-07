//! Current code-graph relationships as a source (P06.A, decision 3).
//!
//! Reads the project `ax.db` only:
//! - `graph_edge_versions`: `source_key`, `target_key`, `kind`, `version`,
//!   `valid_from`, `valid_to`, `commit_id` — only the open row
//!   (`valid_to IS NULL`) at the highest version of each
//!   `(source_key, target_key, kind)`;
//! - `nodes`: `id`, `name`, `qualified_name`, to name both ends (the
//!   qualified name when set, else the name, else the node key).
//!
//! **Id:** `<source key>|<edge kind>|<target key>`, stable across versions.
//!
//! **Statement:** `` `A` calls `B` `` — both names in backticks and the edge
//! kind as the verb, with `_` read as a space. Bounded like every statement.
//!
//! **Authority:** always [`Authority::Authoritative`] (structural fact at
//! the indexed generation).
//!
//! **Revision:** [`revision_hash`] over the id, both keys and names, the
//! kind, `valid_from` and the commit.
//!
//! **Volume bound:** the graph can hold far more edges than knowledge
//! needs, so the source serves at most
//! [`SourceOptions::max_graph_edges`] current edges (default 20 000): the
//! ones with the oldest `valid_from` (then id). Pages and
//! [`Source::revisions`] see the same capped set, so an edge outside the
//! cap simply never becomes knowledge. Each page holds at most
//! `min(limit, batch_size)` edges.
//!
//! **Order:** `updated_at` is `valid_from`; paging is strictly after the
//! `(valid_from, id)` cursor.

use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};

use crate::canonical::revision_hash;
use crate::error::Result;
use crate::model::{KnowledgeType, SourceKind};
use crate::sources::adapters::{bound_statement, page_of, sql_limit, table_exists, SourceOptions};
use crate::sources::{Authority, BoxFuture, Cursor, Page, Source, SourceRecord, SourceScope};

/// The capped set of current edges (`?1` is the cap), oldest first.
macro_rules! current_edges {
    () => {
        "SELECT * FROM (
           SELECT e.source_key || '|' || e.kind || '|' || e.target_key AS id,
                  e.source_key AS source_key, e.target_key AS target_key, e.kind AS kind,
                  e.valid_from AS valid_from, e.commit_id AS commit_id,
                  COALESCE(NULLIF(s.qualified_name, ''), NULLIF(s.name, ''), e.source_key)
                    AS source_name,
                  COALESCE(NULLIF(t.qualified_name, ''), NULLIF(t.name, ''), e.target_key)
                    AS target_name
             FROM graph_edge_versions e
             LEFT JOIN nodes s ON s.id = e.source_key
             LEFT JOIN nodes t ON t.id = e.target_key
            WHERE e.valid_to IS NULL
              AND e.version = (SELECT MAX(x.version) FROM graph_edge_versions x
                                WHERE x.source_key = e.source_key
                                  AND x.target_key = e.target_key
                                  AND x.kind = e.kind)
            ORDER BY valid_from, id
            LIMIT ?1
         )"
    };
}

const PAGE_FROM_START: &str = concat!(current_edges!(), " ORDER BY valid_from, id LIMIT ?2");
const PAGE_AFTER: &str = concat!(
    current_edges!(),
    " WHERE valid_from > ?2 OR (valid_from = ?2 AND id > ?3) ORDER BY valid_from, id LIMIT ?4"
);
const EVERY_ROW: &str = concat!(current_edges!(), " ORDER BY valid_from, id");

/// Read-only adapter over the current code-graph edges.
#[derive(Debug, Clone)]
pub struct CodeRelationshipSource {
    pool: SqlitePool,
    options: SourceOptions,
}

impl CodeRelationshipSource {
    /// An adapter over the project `ax.db` pool.
    pub fn new(pool: SqlitePool, options: SourceOptions) -> Self {
        Self { pool, options }
    }

    async fn available(&self) -> Result<bool> {
        Ok(table_exists(&self.pool, "graph_edge_versions").await?
            && table_exists(&self.pool, "nodes").await?)
    }

    fn cap(&self) -> i64 {
        sql_limit(self.options.max_graph_edges)
    }

    async fn read_page(&self, cursor: Option<&Cursor>, limit: usize) -> Result<Page> {
        if !self.available().await? {
            return Ok(Page::default());
        }
        let rows = self.options.page_rows(limit);
        let fetch = sql_limit(rows.saturating_add(1));
        let found = match cursor {
            None => {
                sqlx::query(PAGE_FROM_START)
                    .bind(self.cap())
                    .bind(fetch)
                    .fetch_all(&self.pool)
                    .await?
            }
            Some(cursor) => {
                sqlx::query(PAGE_AFTER)
                    .bind(self.cap())
                    .bind(cursor.updated_at_ms)
                    .bind(&cursor.id)
                    .bind(fetch)
                    .fetch_all(&self.pool)
                    .await?
            }
        };
        let records = found.iter().map(edge_record).collect::<Result<Vec<_>>>()?;
        Ok(page_of(records, rows))
    }

    async fn read_revisions(&self) -> Result<Vec<(String, String)>> {
        if !self.available().await? {
            return Ok(Vec::new());
        }
        let found = sqlx::query(EVERY_ROW)
            .bind(self.cap())
            .fetch_all(&self.pool)
            .await?;
        found
            .iter()
            .map(|row| edge_record(row).map(|record| (record.id, record.revision)))
            .collect()
    }
}

impl Source for CodeRelationshipSource {
    fn kind(&self) -> SourceKind {
        SourceKind::CodeRelationship
    }

    fn page<'a>(&'a self, cursor: Option<&'a Cursor>, limit: usize) -> BoxFuture<'a, Result<Page>> {
        Box::pin(self.read_page(cursor, limit))
    }

    fn revisions(&self) -> BoxFuture<'_, Result<Vec<(String, String)>>> {
        Box::pin(self.read_revisions())
    }
}

/// `` `A` <kind> `B` `` for an edge, `_` in the kind read as a space.
pub fn edge_statement(source_name: &str, kind: &str, target_name: &str) -> String {
    let verb = kind.trim().replace('_', " ");
    bound_statement(&format!("`{source_name}` {verb} `{target_name}`"))
}

fn edge_record(row: &SqliteRow) -> Result<SourceRecord> {
    let id: String = row.try_get("id")?;
    let source_key: String = row.try_get("source_key")?;
    let target_key: String = row.try_get("target_key")?;
    let kind: String = row.try_get("kind")?;
    let valid_from: i64 = row.try_get("valid_from")?;
    let commit_id: String = row.try_get("commit_id")?;
    let source_name: String = row.try_get("source_name")?;
    let target_name: String = row.try_get("target_name")?;
    let valid_from_text = valid_from.to_string();
    let revision = revision_hash(&[
        ("id", &id),
        ("source_key", &source_key),
        ("target_key", &target_key),
        ("source_name", &source_name),
        ("target_name", &target_name),
        ("kind", &kind),
        ("valid_from", &valid_from_text),
        ("commit", &commit_id),
    ]);
    Ok(SourceRecord {
        kind: SourceKind::CodeRelationship,
        id,
        revision,
        statement: edge_statement(&source_name, &kind, &target_name),
        knowledge_type: KnowledgeType::CodeRelationship,
        authority: Authority::Authoritative,
        tags: Vec::new(),
        author: None,
        created_at_ms: valid_from,
        updated_at_ms: valid_from,
        enabled: true,
        supersedes: Vec::new(),
        anchors_stale: false,
        instruction_like: false,
        scope: SourceScope::from_tags::<&str>(&[], None),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_statements_name_both_ends() {
        assert_eq!(
            edge_statement("a::f", "calls", "b::g"),
            "`a::f` calls `b::g`"
        );
        assert_eq!(
            edge_statement("A", "type_reference", "B"),
            "`A` type reference `B`"
        );
    }
}

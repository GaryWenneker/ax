//! Current code-graph relationships as a source (P06.A, decision 3).
//!
//! Reads the project `ax.db` only, and the **current** code graph the
//! indexer writes (P06-C01-B, audit finding P06-R06-F05):
//! - `edges`: `source`, `target`, `kind` — one relationship per distinct
//!   `(source, target, kind)`; the line and column of each occurrence are
//!   ignored, so a symbol that calls another three times is one record;
//! - `nodes`: `id`, `name`, `qualified_name`, `updated_at`, to name both
//!   ends (the qualified name when set, else the name, else the node key)
//!   and to date the edge. An edge whose end has no node row is skipped;
//! - `graph_edge_versions` (optional): when the table exists and holds an
//!   open row (`valid_to IS NULL`) for the edge, its earliest `valid_from`
//!   is the record's creation time. The indexer does not write this table
//!   today, so it is never required.
//!
//! **Edge kinds.** Only kinds that state a relationship between two
//! symbols are served: [`RELATIONSHIP_EDGE_KINDS`] (`calls`, `imports`,
//! `extends`, `implements`, `overrides`, `instantiates`). Left out as
//! noise: `contains` (file and module structure, one per symbol), `exports`
//! (visibility, not a relationship), `references`, `type_of` and `returns`
//! (every type mention; very many edges), `decorates` (annotations),
//! `covers` (test coverage, owned by the test-impact features) and
//! `documents` (documentation mentions).
//!
//! **Id:** `<source key>|<edge kind>|<target key>`.
//!
//! **Statement:** `` `A` calls `B` `` — both names in backticks and the edge
//! kind as the verb, with `_` read as a space. Bounded like every statement.
//!
//! **Authority:** always [`Authority::Authoritative`] (structural fact at
//! the indexed generation).
//!
//! **Revision:** [`revision_hash`] over stable content only: the id, both
//! keys, both names and the kind. Edge row ids, line numbers and timestamps
//! are left out, so a re-index that rewrites unchanged edges keeps every
//! revision; renaming an end (a new qualified name) is a new revision.
//!
//! **Volume bound:** the graph can hold far more edges than knowledge
//! needs, so the source serves at most [`SourceOptions::max_graph_edges`]
//! relationships (default 20 000): the first ones in id order. The cap
//! depends on content only, never on timestamps. Pages and
//! [`Source::revisions`] see the same capped set, so an edge outside the
//! cap simply never becomes knowledge. Each page holds at most
//! `min(limit, batch_size)` edges.
//!
//! **Order:** `updated_at` is the later `nodes.updated_at` of the two ends,
//! so the edges of a re-indexed file move after an earlier cursor; paging is
//! strictly after the `(updated_at, id)` cursor.

use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};

use crate::canonical::revision_hash;
use crate::error::Result;
use crate::model::{KnowledgeType, SourceKind};
use crate::sources::adapters::{bound_statement, page_of, sql_limit, table_exists, SourceOptions};
use crate::sources::{Authority, BoxFuture, Cursor, Page, Source, SourceRecord, SourceScope};

/// The `edges.kind` values this source serves; see the module docs for the
/// kinds left out and why. Kept in step with the `IN (...)` list of the
/// queries below (a unit test checks it).
pub const RELATIONSHIP_EDGE_KINDS: [&str; 6] = [
    "calls",
    "imports",
    "extends",
    "implements",
    "overrides",
    "instantiates",
];

/// The capped set of current relationships (`?1` is the cap), first in id
/// order. `$history` is the optional join on `graph_edge_versions` and
/// `$valid_from` the expression it contributes.
macro_rules! current_edges {
    ($history:literal, $valid_from:literal) => {
        concat!(
            "SELECT * FROM (
               SELECT DISTINCT
                      e.source || '|' || e.kind || '|' || e.target AS id,
                      e.source AS source_key, e.target AS target_key, e.kind AS kind,
                      COALESCE(NULLIF(s.qualified_name, ''), NULLIF(s.name, ''), e.source)
                        AS source_name,
                      COALESCE(NULLIF(t.qualified_name, ''), NULLIF(t.name, ''), e.target)
                        AS target_name,
                      MAX(s.updated_at, t.updated_at) AS updated_at,
                      MIN(COALESCE(",
            $valid_from,
            ", MAX(s.updated_at, t.updated_at)), MAX(s.updated_at, t.updated_at))
                        AS created_at
                 FROM edges e
                 JOIN nodes s ON s.id = e.source
                 JOIN nodes t ON t.id = e.target ",
            $history,
            "
                WHERE e.kind IN ('calls', 'imports', 'extends', 'implements', 'overrides',
                                 'instantiates')
                ORDER BY id
                LIMIT ?1
             )"
        )
    };
}

/// Every query, with and without the edge history.
macro_rules! edge_queries {
    ($history:literal, $valid_from:literal) => {
        Queries {
            page_from_start: concat!(
                current_edges!($history, $valid_from),
                " ORDER BY updated_at, id LIMIT ?2"
            ),
            page_after: concat!(
                current_edges!($history, $valid_from),
                " WHERE updated_at > ?2 OR (updated_at = ?2 AND id > ?3)",
                " ORDER BY updated_at, id LIMIT ?4"
            ),
            every_row: concat!(
                current_edges!($history, $valid_from),
                " ORDER BY updated_at, id"
            ),
        }
    };
}

struct Queries {
    page_from_start: &'static str,
    page_after: &'static str,
    every_row: &'static str,
}

static WITHOUT_HISTORY: Queries = edge_queries!("", "NULL");

static WITH_HISTORY: Queries = edge_queries!(
    "LEFT JOIN (SELECT source_key, target_key, kind, MIN(valid_from) AS valid_from
                  FROM graph_edge_versions
                 WHERE valid_to IS NULL
                 GROUP BY source_key, target_key, kind) h
           ON h.source_key = e.source AND h.target_key = e.target AND h.kind = e.kind",
    "h.valid_from"
);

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

    /// The queries to run, or `None` while the graph tables do not exist.
    async fn queries(&self) -> Result<Option<&'static Queries>> {
        if !(table_exists(&self.pool, "edges").await? && table_exists(&self.pool, "nodes").await?) {
            return Ok(None);
        }
        if table_exists(&self.pool, "graph_edge_versions").await? {
            Ok(Some(&WITH_HISTORY))
        } else {
            Ok(Some(&WITHOUT_HISTORY))
        }
    }

    fn cap(&self) -> i64 {
        sql_limit(self.options.max_graph_edges)
    }

    async fn read_page(&self, cursor: Option<&Cursor>, limit: usize) -> Result<Page> {
        let Some(queries) = self.queries().await? else {
            return Ok(Page::default());
        };
        let rows = self.options.page_rows(limit);
        let fetch = sql_limit(rows.saturating_add(1));
        let found = match cursor {
            None => {
                sqlx::query(queries.page_from_start)
                    .bind(self.cap())
                    .bind(fetch)
                    .fetch_all(&self.pool)
                    .await?
            }
            Some(cursor) => {
                sqlx::query(queries.page_after)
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
        let Some(queries) = self.queries().await? else {
            return Ok(Vec::new());
        };
        let found = sqlx::query(queries.every_row)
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
    let source_name: String = row.try_get("source_name")?;
    let target_name: String = row.try_get("target_name")?;
    let updated_at: i64 = row.try_get("updated_at")?;
    let created_at: i64 = row.try_get("created_at")?;
    let revision = revision_hash(&[
        ("id", &id),
        ("source_key", &source_key),
        ("target_key", &target_key),
        ("source_name", &source_name),
        ("target_name", &target_name),
        ("kind", &kind),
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
        created_at_ms: created_at,
        updated_at_ms: updated_at,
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

    #[test]
    fn served_kinds_match_the_query_filter() {
        for queries in [&WITH_HISTORY, &WITHOUT_HISTORY] {
            for sql in [
                queries.page_from_start,
                queries.page_after,
                queries.every_row,
            ] {
                for kind in RELATIONSHIP_EDGE_KINDS {
                    assert!(sql.contains(&format!("'{kind}'")), "{kind} missing");
                }
                for left_out in ["'contains'", "'references'", "'covers'", "'documents'"] {
                    assert!(!sql.contains(left_out), "{left_out} served");
                }
            }
        }
        assert!(WITH_HISTORY.every_row.contains("graph_edge_versions"));
        assert!(!WITHOUT_HISTORY.every_row.contains("graph_edge_versions"));
    }
}

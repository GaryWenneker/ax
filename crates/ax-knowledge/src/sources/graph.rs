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
//! **Peer graphs (P14 decision 1, finding F02).** Node replication projects
//! other nodes' code graphs into the same tables under `ax-replica/<origin>/`
//! node ids ([`ax_db::replication::PREFIX`]). They describe another
//! checkout, possibly another branch, so an edge whose source or target id
//! starts with [`PEER_GRAPH_PREFIX`] is never a source. The prefix is
//! compared exactly, as the projection writes it.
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
//! **Reading cost** (audit finding P06-C01-A-F02): the capped set is read
//! with one query (a DISTINCT over the served edges, the cap, a sort) into a
//! snapshot the source instance keeps. [`Source::revisions`] and a page from
//! the start (no cursor) take a new snapshot; a page after a cursor is served
//! from the current snapshot (taking one first when there is none) with a
//! binary search on the `(updated_at, id)` keyset. A run therefore reads the
//! graph a fixed number of times (extraction, reconciliation, re-page),
//! never once per page. The snapshot holds at most the cap of records.
//!
//! **Order:** `updated_at` is the later `nodes.updated_at` of the two ends,
//! so the edges of a re-indexed file move after an earlier cursor; paging is
//! strictly after the `(updated_at, id)` cursor.

use std::sync::{Arc, Mutex, PoisonError};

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

/// The node id prefix of projected peer graphs; edges touching it are not
/// sources. Kept equal to `ax_db::replication::PREFIX` and to the 11-byte
/// `substr` of the queries below (a unit test checks both).
pub const PEER_GRAPH_PREFIX: &str = "ax-replica/";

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
                  AND substr(e.source, 1, 11) != 'ax-replica/'
                  AND substr(e.target, 1, 11) != 'ax-replica/'
                ORDER BY id
                LIMIT ?1
             )"
        )
    };
}

/// The whole capped set, in `(updated_at, id)` order: one read per snapshot.
macro_rules! every_edge {
    ($history:literal, $valid_from:literal) => {
        concat!(
            current_edges!($history, $valid_from),
            " ORDER BY updated_at, id"
        )
    };
}

static WITHOUT_HISTORY: &str = every_edge!("", "NULL");

static WITH_HISTORY: &str = every_edge!(
    "LEFT JOIN (SELECT source_key, target_key, kind, MIN(valid_from) AS valid_from
                  FROM graph_edge_versions
                 WHERE valid_to IS NULL
                 GROUP BY source_key, target_key, kind) h
           ON h.source_key = e.source AND h.target_key = e.target AND h.kind = e.kind",
    "h.valid_from"
);

/// The capped set as last read, in `(updated_at, id)` order. A clone of the
/// source starts without one.
#[derive(Default)]
struct Snapshot(Mutex<Option<Arc<Vec<SourceRecord>>>>);

impl Snapshot {
    fn get(&self) -> Option<Arc<Vec<SourceRecord>>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(&self, records: Arc<Vec<SourceRecord>>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(records);
    }
}

impl Clone for Snapshot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let held = self.get().map(|records| records.len());
        f.debug_struct("Snapshot").field("records", &held).finish()
    }
}

/// Read-only adapter over the current code-graph edges.
#[derive(Debug, Clone)]
pub struct CodeRelationshipSource {
    pool: SqlitePool,
    options: SourceOptions,
    snapshot: Snapshot,
}

impl CodeRelationshipSource {
    /// An adapter over the project `ax.db` pool.
    pub fn new(pool: SqlitePool, options: SourceOptions) -> Self {
        Self {
            pool,
            options,
            snapshot: Snapshot::default(),
        }
    }

    /// The query to run, or `None` while the graph tables do not exist.
    async fn query(&self) -> Result<Option<&'static str>> {
        if !(table_exists(&self.pool, "edges").await? && table_exists(&self.pool, "nodes").await?) {
            return Ok(None);
        }
        if table_exists(&self.pool, "graph_edge_versions").await? {
            Ok(Some(WITH_HISTORY))
        } else {
            Ok(Some(WITHOUT_HISTORY))
        }
    }

    fn cap(&self) -> i64 {
        sql_limit(self.options.max_graph_edges)
    }

    /// Read the capped set once and keep it as the current snapshot.
    async fn refresh(&self) -> Result<Arc<Vec<SourceRecord>>> {
        let records = match self.query().await? {
            None => Vec::new(),
            Some(sql) => sqlx::query(sql)
                .bind(self.cap())
                .fetch_all(&self.pool)
                .await?
                .iter()
                .map(edge_record)
                .collect::<Result<Vec<_>>>()?,
        };
        let records = Arc::new(records);
        self.snapshot.set(Arc::clone(&records));
        Ok(records)
    }

    /// A page from the start takes a new snapshot; a page after a cursor
    /// continues the current one.
    async fn read_page(&self, cursor: Option<&Cursor>, limit: usize) -> Result<Page> {
        let records = match (cursor, self.snapshot.get()) {
            (Some(_), Some(records)) => records,
            _ => self.refresh().await?,
        };
        let rows = self.options.page_rows(limit);
        let start = match cursor {
            None => 0,
            Some(cursor) => records.partition_point(|record| {
                (record.updated_at_ms, record.id.as_str())
                    <= (cursor.updated_at_ms, cursor.id.as_str())
            }),
        };
        let page: Vec<SourceRecord> = records
            .iter()
            .skip(start)
            .take(rows.saturating_add(1))
            .cloned()
            .collect();
        Ok(page_of(page, rows))
    }

    async fn read_revisions(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .refresh()
            .await?
            .iter()
            .map(|record| (record.id.clone(), record.revision.clone()))
            .collect())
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
        for sql in [WITH_HISTORY, WITHOUT_HISTORY] {
            for kind in RELATIONSHIP_EDGE_KINDS {
                assert!(sql.contains(&format!("'{kind}'")), "{kind} missing");
            }
            for left_out in ["'contains'", "'references'", "'covers'", "'documents'"] {
                assert!(!sql.contains(left_out), "{left_out} served");
            }
        }
        assert!(WITH_HISTORY.contains("graph_edge_versions"));
        assert!(!WITHOUT_HISTORY.contains("graph_edge_versions"));
    }

    async fn graph_db() -> (tempfile::TempDir, ax_db::Database) {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join(".ax")).expect("ax dir");
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .expect("open ax.db");
        sqlx::query(
            "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language,
                                start_line, end_line, start_column, end_column, updated_at) VALUES
               ('a', 'function', 'run', 'app::run', 'src/a.rs', 'rust', 1, 2, 0, 0, 10),
               ('b', 'struct', 'Loader', 'app::Loader', 'src/b.rs', 'rust', 1, 2, 0, 0, 20),
               ('ax-replica/peer-1/a', 'function', 'run', 'app::run', 'src/a.rs', 'rust',
                1, 2, 0, 0, 30),
               ('ax-replica/peer-1/b', 'struct', 'Loader', 'app::Loader', 'src/b.rs', 'rust',
                1, 2, 0, 0, 30),
               ('ax-replica/peer-1/c', 'trait', 'Load', 'app::Load', 'src/c.rs', 'rust',
                1, 2, 0, 0, 30)",
        )
        .execute(db.pool())
        .await
        .expect("nodes");
        (dir, db)
    }

    async fn edge(pool: &SqlitePool, source: &str, target: &str, kind: &str) {
        sqlx::query(
            "INSERT INTO edges (source, target, kind, line, col) VALUES (?1, ?2, ?3, 1, 0)",
        )
        .bind(source)
        .bind(target)
        .bind(kind)
        .execute(pool)
        .await
        .expect("edge");
    }

    async fn served(source: &CodeRelationshipSource) -> Vec<SourceRecord> {
        let page = source.page(None, 100).await.expect("page");
        assert!(page.next.is_none());
        page.records
    }

    /// F02 (P14 decision 1): edges of a projected peer graph, or edges that
    /// reach into one, are neither paged nor listed, and do not use the cap.
    #[tokio::test]
    async fn peer_graph_edges_are_not_sources() {
        assert_eq!(PEER_GRAPH_PREFIX, ax_db::replication::PREFIX);
        assert_eq!(PEER_GRAPH_PREFIX.len(), 11);
        for sql in [WITH_HISTORY, WITHOUT_HISTORY] {
            assert!(sql.contains("substr(e.source, 1, 11) != 'ax-replica/'"));
            assert!(sql.contains("substr(e.target, 1, 11) != 'ax-replica/'"));
        }

        let (_dir, db) = graph_db().await;
        let pool = db.pool();
        edge(pool, "ax-replica/peer-1/a", "ax-replica/peer-1/b", "calls").await;
        edge(
            pool,
            "ax-replica/peer-1/b",
            "ax-replica/peer-1/c",
            "implements",
        )
        .await;
        edge(pool, "a", "ax-replica/peer-1/c", "calls").await;
        edge(pool, "ax-replica/peer-1/a", "b", "imports").await;

        let source = CodeRelationshipSource::new(
            pool.clone(),
            SourceOptions {
                max_graph_edges: 1,
                ..SourceOptions::default()
            },
        );
        assert!(served(&source).await.is_empty());
        assert!(source.revisions().await.expect("revisions").is_empty());

        // A local edge added after them is served despite the cap of one:
        // peer edges never take its place.
        edge(pool, "a", "b", "calls").await;
        let records = served(&source).await;
        let ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["a|calls|b"]);
    }

    /// The filter leaves the local graph as it was: same ids, statements,
    /// authority and revisions as before P14.
    #[tokio::test]
    async fn local_graph_edges_still_are() {
        let (_dir, db) = graph_db().await;
        let pool = db.pool();
        edge(pool, "a", "b", "calls").await;
        edge(pool, "ax-replica/peer-1/a", "ax-replica/peer-1/b", "calls").await;

        let source = CodeRelationshipSource::new(pool.clone(), SourceOptions::default());
        let records = served(&source).await;
        assert_eq!(records.len(), 1);
        let local = &records[0];
        assert_eq!(local.id, "a|calls|b");
        assert_eq!(local.statement, "`app::run` calls `app::Loader`");
        assert_eq!(local.authority, Authority::Authoritative);
        assert!(local.is_authoritative());
        assert_eq!(
            local.revision,
            revision_hash(&[
                ("id", "a|calls|b"),
                ("source_key", "a"),
                ("target_key", "b"),
                ("source_name", "app::run"),
                ("target_name", "app::Loader"),
                ("kind", "calls"),
            ])
        );
        assert_eq!(
            source.revisions().await.expect("revisions"),
            vec![(local.id.clone(), local.revision.clone())]
        );
    }
}

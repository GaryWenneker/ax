//! Query layer for ax database.

use std::collections::HashMap;

use ax_types::{
    Edge, EdgeConfidence, EdgeKind, FileRecord, GraphStats, Language, Node, NodeKind, Provenance,
    ReferenceKind, SearchOptions, SearchResult, UnresolvedReference, Visibility,
};
use sqlx::SqlitePool;

use ax_utils::errors::{AxError, DatabaseError};

pub struct QueryBuilder {
    pool: SqlitePool,
    node_cache: Option<std::sync::Arc<NodeReadCache>>,
}

/// Memoized `get_nodes_by_name` / `get_nodes_by_file` results.
///
/// Only for a phase that reads nodes many times and writes none, such as the
/// reference-resolution loop: each lookup otherwise costs a round trip to the
/// SQLite worker thread, tens of thousands of times per index.
#[derive(Default)]
struct NodeReadCache {
    by_name: std::sync::Mutex<HashMap<String, Vec<Node>>>,
    by_file: std::sync::Mutex<HashMap<String, Vec<Node>>>,
}

/// Entries per map before the cache starts over, to bound memory on huge projects.
const NODE_CACHE_MAX_ENTRIES: usize = 50_000;

fn cache_get(map: &std::sync::Mutex<HashMap<String, Vec<Node>>>, key: &str) -> Option<Vec<Node>> {
    map.lock().ok()?.get(key).cloned()
}

fn cache_put(map: &std::sync::Mutex<HashMap<String, Vec<Node>>>, key: String, nodes: &[Node]) {
    if let Ok(mut map) = map.lock() {
        if map.len() >= NODE_CACHE_MAX_ENTRIES {
            map.clear();
        }
        map.insert(key, nodes.to_vec());
    }
}

/// Whether `nodes n` is a namespace, as an SQL condition. C# has the kind `module` for it.
///
/// A Ruby module is not one. Those with the same name often hold different code, such as every
/// `ClassMethods` of a project.
pub const IS_NAMESPACE: &str =
    "(n.kind = 'namespace' OR (n.kind = 'module' AND n.language = 'csharp'))";

/// [`IS_NAMESPACE`] for a node that was read.
pub fn is_namespace(node: &Node) -> bool {
    match node.kind {
        NodeKind::Namespace => true,
        NodeKind::Module => node.language == Language::Csharp,
        _ => false,
    }
}

/// An SQL condition on `nodes n`: of a namespace that several files add to, only the part in the
/// file with the shortest path.
///
/// Every file that adds to a namespace opens it again, and each part is a symbol. Where symbols
/// are looked up by text, the parts would push out the code inside them: they all have the same
/// name. `part_filter` holds more conditions, on `part`, for a lookup that cannot return every
/// part.
pub fn one_part_per_namespace(part_filter: &str) -> String {
    format!(
        "NOT ({IS_NAMESPACE} AND EXISTS (
            SELECT 1 FROM nodes part
            WHERE part.name = n.name AND part.kind = n.kind AND part.language = n.language
              AND (length(part.file_path), part.file_path)
                < (length(n.file_path), n.file_path){part_filter}))"
    )
}

impl QueryBuilder {
    pub fn new(pool: SqlitePool) -> Self {
        Self {
            pool,
            node_cache: None,
        }
    }

    /// Begin a transaction that writes, with the write lock taken first
    /// (`BEGIN IMMEDIATE`). A deferred transaction can hold a read snapshot
    /// before its first write: the FTS index of `nodes` reads its own tables
    /// when a connection first uses it. SQLite refuses that upgrade at once
    /// while another process writes, whatever the busy timeout, so a sync
    /// failed with "database is locked" beside the orchestration service.
    /// Taking the lock first makes the write wait as the busy timeout says.
    async fn begin_write(&self) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, AxError> {
        self.pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|e| self.sql_err(e))
    }

    /// A query builder on the same pool that memoizes node lookups by name and
    /// by file. Use it only while no nodes are written; writes through it do
    /// not invalidate the cache.
    pub fn with_node_read_cache(&self) -> Self {
        Self {
            pool: self.pool.clone(),
            node_cache: Some(std::sync::Arc::new(NodeReadCache::default())),
        }
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    fn sql_err(&self, err: sqlx::Error) -> AxError {
        let message = err.to_string();
        // The SQL error is the result. Failing to write the incident file must not hide it.
        let _ = crate::integrity::note_sql_incident(
            self.pool.connect_options().get_filename(),
            &message,
        );
        AxError::Database(DatabaseError::new(message))
    }

    pub async fn upsert_node(&self, node: &Node) -> Result<(), AxError> {
        sqlx::query(
            r#"
            INSERT INTO nodes (
                id, kind, name, qualified_name, file_path, language,
                start_line, end_line, start_column, end_column,
                docstring, signature, visibility, is_exported, is_async,
                is_static, is_abstract, decorators, type_parameters, return_type, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(id) DO UPDATE SET
                kind=excluded.kind, name=excluded.name, qualified_name=excluded.qualified_name,
                file_path=excluded.file_path, language=excluded.language,
                start_line=excluded.start_line, end_line=excluded.end_line,
                start_column=excluded.start_column, end_column=excluded.end_column,
                docstring=excluded.docstring, signature=excluded.signature,
                visibility=excluded.visibility, is_exported=excluded.is_exported,
                is_async=excluded.is_async, is_static=excluded.is_static,
                is_abstract=excluded.is_abstract, decorators=excluded.decorators,
                type_parameters=excluded.type_parameters, return_type=excluded.return_type,
                updated_at=excluded.updated_at
            "#,
        )
        .bind(&node.id)
        .bind(node.kind.as_str())
        .bind(&node.name)
        .bind(&node.qualified_name)
        .bind(&node.file_path)
        .bind(node.language.as_str())
        .bind(node.start_line)
        .bind(node.end_line)
        .bind(node.start_column)
        .bind(node.end_column)
        .bind(&node.docstring)
        .bind(&node.signature)
        .bind(node.visibility.map(|v| match v {
            Visibility::Public => "public",
            Visibility::Private => "private",
            Visibility::Protected => "protected",
            Visibility::Internal => "internal",
        }))
        .bind(node.is_exported.unwrap_or(false))
        .bind(node.is_async.unwrap_or(false))
        .bind(node.is_static.unwrap_or(false))
        .bind(node.is_abstract.unwrap_or(false))
        .bind(
            node.decorators
                .as_ref()
                .map(|d| serde_json::to_string(d).unwrap_or_default()),
        )
        .bind(
            node.type_parameters
                .as_ref()
                .map(|t| serde_json::to_string(t).unwrap_or_default()),
        )
        .bind(&node.return_type)
        .bind(node.updated_at)
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    pub async fn upsert_edge(&self, edge: &Edge) -> Result<(), AxError> {
        sqlx::query(
            r#"
            INSERT OR IGNORE INTO edges (source, target, kind, metadata, line, col, provenance, confidence)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&edge.source)
        .bind(&edge.target)
        .bind(edge.kind.as_str())
        .bind(edge.metadata.as_ref().map(|m| serde_json::to_string(m).unwrap_or_default()))
        .bind(edge.line)
        .bind(edge.column)
        .bind(edge.provenance.map(|p| match p {
            Provenance::TreeSitter => "tree-sitter",
            Provenance::Scip => "scip",
            Provenance::Heuristic => "heuristic",
            Provenance::Lsp => "lsp",
        }))
        .bind(edge_confidence_str(edge))
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    /// CG: `insertNodes` — multi-row upsert in a single transaction.
    /// Chunked to stay well under SQLite's bind-variable limit.
    pub async fn upsert_nodes(&self, nodes: &[Node]) -> Result<(), AxError> {
        if nodes.is_empty() {
            return Ok(());
        }
        // 21 columns per row; 400 rows = 8,400 binds per statement.
        const CHUNK: usize = 400;
        let mut tx = self.begin_write().await?;
        for chunk in nodes.chunks(CHUNK) {
            let mut qb = sqlx::QueryBuilder::new(
                "INSERT INTO nodes (
                    id, kind, name, qualified_name, file_path, language,
                    start_line, end_line, start_column, end_column,
                    docstring, signature, visibility, is_exported, is_async,
                    is_static, is_abstract, decorators, type_parameters, return_type, updated_at
                ) ",
            );
            qb.push_values(chunk, |mut b, node| {
                b.push_bind(&node.id)
                    .push_bind(node.kind.as_str())
                    .push_bind(&node.name)
                    .push_bind(&node.qualified_name)
                    .push_bind(&node.file_path)
                    .push_bind(node.language.as_str())
                    .push_bind(node.start_line)
                    .push_bind(node.end_line)
                    .push_bind(node.start_column)
                    .push_bind(node.end_column)
                    .push_bind(&node.docstring)
                    .push_bind(&node.signature)
                    .push_bind(node.visibility.map(|v| match v {
                        Visibility::Public => "public",
                        Visibility::Private => "private",
                        Visibility::Protected => "protected",
                        Visibility::Internal => "internal",
                    }))
                    .push_bind(node.is_exported.unwrap_or(false))
                    .push_bind(node.is_async.unwrap_or(false))
                    .push_bind(node.is_static.unwrap_or(false))
                    .push_bind(node.is_abstract.unwrap_or(false))
                    .push_bind(
                        node.decorators
                            .as_ref()
                            .map(|d| serde_json::to_string(d).unwrap_or_default()),
                    )
                    .push_bind(
                        node.type_parameters
                            .as_ref()
                            .map(|t| serde_json::to_string(t).unwrap_or_default()),
                    )
                    .push_bind(&node.return_type)
                    .push_bind(node.updated_at);
            });
            qb.push(
                " ON CONFLICT(id) DO UPDATE SET
                    kind=excluded.kind, name=excluded.name, qualified_name=excluded.qualified_name,
                    file_path=excluded.file_path, language=excluded.language,
                    start_line=excluded.start_line, end_line=excluded.end_line,
                    start_column=excluded.start_column, end_column=excluded.end_column,
                    docstring=excluded.docstring, signature=excluded.signature,
                    visibility=excluded.visibility, is_exported=excluded.is_exported,
                    is_async=excluded.is_async, is_static=excluded.is_static,
                    is_abstract=excluded.is_abstract, decorators=excluded.decorators,
                    type_parameters=excluded.type_parameters, return_type=excluded.return_type,
                    updated_at=excluded.updated_at",
            );
            qb.build()
                .execute(&mut *tx)
                .await
                .map_err(|e| self.sql_err(e))?;
        }
        tx.commit().await.map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    pub async fn upsert_edges(&self, edges: &[Edge]) -> Result<(), AxError> {
        if edges.is_empty() {
            return Ok(());
        }
        // 8 columns per row; 875 rows = 7,000 binds per statement.
        const CHUNK: usize = 875;
        let mut tx = self.begin_write().await?;
        for chunk in edges.chunks(CHUNK) {
            let mut qb = sqlx::QueryBuilder::new(
                "INSERT OR IGNORE INTO edges (source, target, kind, metadata, line, col, provenance, confidence) ",
            );
            qb.push_values(chunk, |mut b, edge| {
                b.push_bind(&edge.source)
                    .push_bind(&edge.target)
                    .push_bind(edge.kind.as_str())
                    .push_bind(
                        edge.metadata
                            .as_ref()
                            .map(|m| serde_json::to_string(m).unwrap_or_default()),
                    )
                    .push_bind(edge.line)
                    .push_bind(edge.column)
                    .push_bind(edge.provenance.map(|p| match p {
                        Provenance::TreeSitter => "tree-sitter",
                        Provenance::Scip => "scip",
                        Provenance::Heuristic => "heuristic",
                        Provenance::Lsp => "lsp",
                    }))
                    .push_bind(edge_confidence_str(edge));
            });
            qb.build()
                .execute(&mut *tx)
                .await
                .map_err(|e| self.sql_err(e))?;
        }
        tx.commit().await.map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    pub async fn delete_nodes_by_file(&self, file_path: &str) -> Result<(), AxError> {
        self.clear_file(file_path).await
    }

    /// CG: `deleteFile` — remove file record, nodes (cascade edges), unresolved
    /// refs, and stored source.
    ///
    /// Stored source must not outlive its `files` row: without the row there is
    /// no `content_hash` to validate the text against, so a reader could never
    /// tell fresh from stale.
    pub async fn clear_file(&self, file_path: &str) -> Result<(), AxError> {
        self.clear_file_inner(file_path, true).await
    }

    /// Same as [`Self::clear_file`] but keeps the stored source.
    ///
    /// Used by the re-index path, which writes `file_contents` while it still
    /// holds the text in memory and only afterwards replaces nodes and the
    /// `files` row. Dropping the source here would erase what was just stored.
    pub async fn clear_file_for_reindex(&self, file_path: &str) -> Result<(), AxError> {
        self.clear_file_inner(file_path, false).await
    }

    async fn clear_file_inner(&self, file_path: &str, drop_content: bool) -> Result<(), AxError> {
        if crate::replication::is_replica(file_path) {
            return Ok(());
        }
        let mut tx = self.begin_write().await?;
        sqlx::query("DELETE FROM unresolved_refs WHERE file_path = ?")
            .bind(file_path)
            .execute(&mut *tx)
            .await
            .map_err(|e| self.sql_err(e))?;
        sqlx::query("DELETE FROM nodes WHERE file_path = ?")
            .bind(file_path)
            .execute(&mut *tx)
            .await
            .map_err(|e| self.sql_err(e))?;
        sqlx::query("DELETE FROM files WHERE path = ?")
            .bind(file_path)
            .execute(&mut *tx)
            .await
            .map_err(|e| self.sql_err(e))?;
        if drop_content {
            sqlx::query("DELETE FROM file_contents WHERE path = ?")
                .bind(file_path)
                .execute(&mut *tx)
                .await
                .map_err(|e| self.sql_err(e))?;
        }
        tx.commit().await.map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    pub async fn upsert_file(&self, file: &FileRecord) -> Result<(), AxError> {
        sqlx::query(
            r#"
            INSERT INTO files (path, content_hash, language, size, modified_at, indexed_at, node_count, errors)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(path) DO UPDATE SET
                content_hash=excluded.content_hash, language=excluded.language,
                size=excluded.size, modified_at=excluded.modified_at,
                indexed_at=excluded.indexed_at, node_count=excluded.node_count,
                errors=excluded.errors
            "#,
        )
        .bind(&file.path)
        .bind(&file.content_hash)
        .bind(file.language.as_str())
        .bind(file.size)
        .bind(file.modified_at)
        .bind(file.indexed_at)
        .bind(file.node_count)
        .bind(file.errors.as_ref().map(|e| serde_json::to_string(e).unwrap_or_default()))
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    /// Store a file's text in the source store so graph reads never touch disk.
    ///
    /// `content_hash` must be the same hash written to `files.content_hash` for
    /// this path — the read path compares the two to detect staleness. Content
    /// over [`crate::source_store_cap_bytes`] is not stored: the row is removed
    /// so a read reports "not stored" rather than serving a truncated body.
    pub async fn upsert_file_content(
        &self,
        path: &str,
        content_hash: &str,
        content: &str,
    ) -> Result<(), AxError> {
        let byte_len = content.len();
        if byte_len > crate::source_store_cap_bytes() {
            return self.delete_file_content(path).await;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        sqlx::query(
            r#"
            INSERT INTO file_contents (path, content_hash, content, byte_len, updated_at)
            VALUES (?, ?, ?, ?, ?)
            ON CONFLICT(path) DO UPDATE SET
                content_hash=excluded.content_hash, content=excluded.content,
                byte_len=excluded.byte_len, updated_at=excluded.updated_at
            "#,
        )
        .bind(path)
        .bind(content_hash)
        .bind(content)
        .bind(byte_len as i64)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    /// Fetch stored source for a path. `None` means "not stored" — never a
    /// licence to read the file from disk.
    pub async fn get_file_content(&self, path: &str) -> Result<Option<StoredContent>, AxError> {
        let row = sqlx::query_as::<_, StoredContent>(
            "SELECT path, content_hash, content, byte_len FROM file_contents WHERE path = ?",
        )
        .bind(path)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(row)
    }

    /// Everything a query-time snippet read needs, in one round trip: the stored
    /// text plus the `files` row it must agree with.
    ///
    /// `Ok(None)` means the path is not in the graph at all. A row with
    /// `stored_content: None` means the source was never stored (or exceeded the
    /// cap) — the caller must report that, not fall back to reading the file.
    pub async fn lookup_source(&self, path: &str) -> Result<Option<SourceLookup>, AxError> {
        let row = sqlx::query_as::<_, SourceLookup>(
            r#"
            SELECT f.content_hash AS indexed_hash,
                   f.size         AS indexed_size,
                   c.content_hash AS stored_hash,
                   c.content      AS stored_content
            FROM files f
            LEFT JOIN file_contents c ON c.path = f.path
            WHERE f.path = ?
            "#,
        )
        .bind(path)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(row)
    }

    /// Indexed paths whose stored source no longer matches `files.content_hash`,
    /// restricted to `paths`. Pure SQL — no filesystem access.
    pub async fn stale_source_paths(&self, paths: &[String]) -> Result<Vec<String>, AxError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        const CHUNK: usize = 900;
        let mut stale = Vec::new();
        for chunk in paths.chunks(CHUNK) {
            let mut qb = sqlx::QueryBuilder::new(
                "SELECT f.path FROM files f
                 JOIN file_contents c ON c.path = f.path
                 WHERE f.content_hash <> c.content_hash AND f.path IN (",
            );
            let mut separated = qb.separated(", ");
            for p in chunk {
                separated.push_bind(p);
            }
            separated.push_unseparated(")");
            let rows: Vec<String> = qb
                .build_query_scalar()
                .fetch_all(&self.pool)
                .await
                .map_err(|e| self.sql_err(e))?;
            stale.extend(rows);
        }
        Ok(stale)
    }

    /// Paths that already have stored source — used to find the backfill gap on
    /// databases indexed before the source store existed (pre-v17).
    pub async fn get_file_content_paths(
        &self,
    ) -> Result<std::collections::HashSet<String>, AxError> {
        let rows: Vec<String> = sqlx::query_scalar("SELECT path FROM file_contents")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().collect())
    }

    /// Drop stored source for paths the `files` table does not know about, and
    /// report how many rows went. Such rows can never be served — snippets are
    /// resolved through the graph — so they are pure weight in ax.db. They exist
    /// because a binary shipped before this prune stored text for every path it
    /// was handed, including build output the parser never claimed.
    pub async fn prune_orphan_file_contents(&self) -> Result<u32, AxError> {
        let result =
            sqlx::query("DELETE FROM file_contents WHERE path NOT IN (SELECT path FROM files)")
                .execute(&self.pool)
                .await
                .map_err(|e| self.sql_err(e))?;
        Ok(result.rows_affected() as u32)
    }

    pub async fn delete_file_content(&self, path: &str) -> Result<(), AxError> {
        sqlx::query("DELETE FROM file_contents WHERE path = ?")
            .bind(path)
            .execute(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    /// Coverage of the source store: (files with stored text, files it should cover).
    /// A gap means those snippets come back "not stored" until the next index.
    ///
    /// The denominator is not `COUNT(*) FROM files`. That table also holds rows for
    /// files no parser claims — SVG assets, `.o` and `.rmeta` build output the
    /// watcher reported — and rows for files over the store cap. None of them can
    /// own a node, so none can ever be asked for a snippet; counting them would
    /// report a permanent gap that no re-index can close.
    pub async fn source_store_coverage(&self) -> Result<(i64, i64), AxError> {
        // Both sides count the same files. `file_contents` also holds the
        // source of manifests (`Cargo.toml`, `package.json`: language
        // `unknown`), which `expected` leaves out, so counting every stored row
        // showed more stored than expected (2,110 of 2,041).
        let (stored, expected): (i64, i64) = sqlx::query_as(
            "SELECT COALESCE(SUM(EXISTS (SELECT 1 FROM file_contents c WHERE c.path = f.path)), 0),
                    COUNT(*)
             FROM files f WHERE f.language != 'unknown' AND f.size <= ?",
        )
        .bind(crate::source_store_cap_bytes() as i64)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok((stored, expected))
    }

    pub async fn get_node_by_id(&self, id: &str) -> Result<Option<Node>, AxError> {
        let row = sqlx::query_as::<_, NodeRow>("SELECT * FROM nodes WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(row.map(|r| r.into_node()))
    }

    /// Batch fetch nodes by id — avoids N+1 round trips in graph traversal.
    pub async fn get_nodes_by_ids(&self, ids: &[String]) -> Result<Vec<Node>, AxError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        const CHUNK: usize = 900;
        let mut nodes = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(CHUNK) {
            let mut qb = sqlx::QueryBuilder::new("SELECT * FROM nodes WHERE id IN (");
            let mut separated = qb.separated(", ");
            for id in chunk {
                separated.push_bind(id);
            }
            separated.push_unseparated(")");
            let rows: Vec<NodeRow> = qb
                .build_query_as()
                .fetch_all(&self.pool)
                .await
                .map_err(|e| self.sql_err(e))?;
            nodes.extend(rows.into_iter().map(|r| r.into_node()));
        }
        Ok(nodes)
    }

    pub async fn get_nodes_by_file(&self, file_path: &str) -> Result<Vec<Node>, AxError> {
        if let Some(hit) = self
            .node_cache
            .as_ref()
            .and_then(|c| cache_get(&c.by_file, file_path))
        {
            return Ok(hit);
        }
        let rows = sqlx::query_as::<_, NodeRow>("SELECT * FROM nodes WHERE file_path = ?")
            .bind(file_path)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        let nodes: Vec<Node> = rows.into_iter().map(|r| r.into_node()).collect();
        if let Some(c) = &self.node_cache {
            cache_put(&c.by_file, file_path.to_string(), &nodes);
        }
        Ok(nodes)
    }

    /// One page of non-exported nodes of `kinds` that no edge other than
    /// `contains` points at, in a stable order (file, line, id). Callers page
    /// with `offset` until a page comes back shorter than `limit`.
    pub async fn get_unreferenced_nodes(
        &self,
        kinds: &[NodeKind],
        limit: u32,
        offset: u64,
    ) -> Result<Vec<Node>, AxError> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let ph = kinds.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT n.* FROM nodes n \
             WHERE n.kind IN ({ph}) AND COALESCE(n.is_exported, 0) = 0 \
             AND NOT EXISTS (SELECT 1 FROM edges e WHERE e.target = n.id AND e.kind != ?) \
             ORDER BY n.file_path, n.start_line, n.id LIMIT ? OFFSET ?"
        );
        // Safe: only a `?` placeholder list is interpolated; kinds are bound.
        let mut query = sqlx::query_as::<_, NodeRow>(sqlx::AssertSqlSafe(sql));
        for kind in kinds {
            query = query.bind(kind.as_str());
        }
        let rows = query
            .bind(EdgeKind::Contains.as_str())
            .bind(i64::from(limit))
            .bind(i64::try_from(offset).unwrap_or(i64::MAX))
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().map(|r| r.into_node()).collect())
    }

    pub async fn get_nodes_by_name(&self, name: &str) -> Result<Vec<Node>, AxError> {
        // SQLite's lower() folds ASCII only, so the cache key does the same.
        let key = name.to_ascii_lowercase();
        if let Some(hit) = self
            .node_cache
            .as_ref()
            .and_then(|c| cache_get(&c.by_name, &key))
        {
            return Ok(hit);
        }
        let rows = sqlx::query_as::<_, NodeRow>("SELECT * FROM nodes WHERE lower(name) = lower(?)")
            .bind(name)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        let nodes: Vec<Node> = rows.into_iter().map(|r| r.into_node()).collect();
        if let Some(c) = &self.node_cache {
            cache_put(&c.by_name, key, &nodes);
        }
        Ok(nodes)
    }

    pub async fn get_outgoing_edges(
        &self,
        node_id: &str,
        kinds: Option<&[EdgeKind]>,
    ) -> Result<Vec<Edge>, AxError> {
        let rows = if let Some(kinds) = kinds {
            let placeholders: Vec<String> = kinds.iter().map(|k| k.as_str().to_string()).collect();
            let sql = format!(
                "SELECT source, target, kind, metadata, line, col, provenance, confidence FROM edges WHERE source = ? AND kind IN ({})",
                placeholders.iter().map(|_| "?").collect::<Vec<_>>().join(",")
            );
            // Safe: only a `?` placeholder list is interpolated.
            let mut query = sqlx::query_as::<_, EdgeRow>(sqlx::AssertSqlSafe(sql)).bind(node_id);
            for k in kinds {
                query = query.bind(k.as_str());
            }
            query
                .fetch_all(&self.pool)
                .await
                .map_err(|e| self.sql_err(e))?
        } else {
            sqlx::query_as::<_, EdgeRow>(
                "SELECT source, target, kind, metadata, line, col, provenance, confidence FROM edges WHERE source = ?",
            )
            .bind(node_id)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?
        };
        Ok(rows.into_iter().map(|r| r.into_edge()).collect())
    }

    /// Edges from doc and contract nodes (`doc:…`, `contract:…`) into nodes
    /// of `file_path`. A scoped re-extract deletes those nodes, which drops
    /// these edges by cascade; the caller stores them again afterwards.
    pub async fn get_doc_edges_into_file(&self, file_path: &str) -> Result<Vec<Edge>, AxError> {
        let rows = sqlx::query_as::<_, EdgeRow>(
            "SELECT e.source, e.target, e.kind, e.metadata, e.line, e.col, e.provenance, e.confidence \
             FROM edges e JOIN nodes n ON n.id = e.target \
             WHERE n.file_path = ? AND (e.source LIKE 'doc:%' OR e.source LIKE 'contract:%')",
        )
        .bind(file_path)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().map(|r| r.into_edge()).collect())
    }

    pub async fn get_incoming_edges(&self, node_id: &str) -> Result<Vec<Edge>, AxError> {
        let rows = sqlx::query_as::<_, EdgeRow>(
            "SELECT source, target, kind, metadata, line, col, provenance, confidence FROM edges WHERE target = ?",
        )
        .bind(node_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().map(|r| r.into_edge()).collect())
    }

    /// Fetch every edge in the graph. Used by whole-graph analysis
    /// (community detection, god-node ranking).
    pub async fn get_all_edges(&self) -> Result<Vec<Edge>, AxError> {
        let rows = sqlx::query_as::<_, EdgeRow>(
            "SELECT source, target, kind, metadata, line, col, provenance, confidence FROM edges",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().map(|r| r.into_edge()).collect())
    }

    /// Fetch every node in the graph. Used by whole-graph analysis.
    pub async fn get_all_nodes(&self) -> Result<Vec<Node>, AxError> {
        let rows = sqlx::query_as::<_, NodeRow>("SELECT * FROM nodes")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().map(|r| r.into_node()).collect())
    }

    /// Replace all stored community assignments in a single transaction.
    pub async fn replace_node_communities(
        &self,
        assignments: &[(String, i64, Option<String>)],
    ) -> Result<(), AxError> {
        let now = now_ms();
        let mut tx = self.begin_write().await?;
        sqlx::query("DELETE FROM node_communities WHERE node_id NOT GLOB 'ax-replica/*'")
            .execute(&mut *tx)
            .await
            .map_err(|e| self.sql_err(e))?;
        if !assignments.is_empty() {
            let offset:i64=sqlx::query_scalar("SELECT COALESCE(MAX(community_id)+1,0) FROM node_communities WHERE node_id GLOB 'ax-replica/*'").fetch_one(&mut *tx).await.map_err(|e| self.sql_err(e))?;
            const CHUNK: usize = 800;
            let native: Vec<_> = assignments
                .iter()
                .filter(|(id, _, _)| !crate::replication::is_replica(id))
                .cloned()
                .collect();
            for chunk in native.chunks(CHUNK) {
                let mut qb = sqlx::QueryBuilder::new(
                    "INSERT OR REPLACE INTO node_communities (node_id, community_id, community_label, computed_at) ",
                );
                qb.push_values(chunk, |mut b, (node_id, community_id, label)| {
                    b.push_bind(node_id)
                        .push_bind(community_id + offset)
                        .push_bind(label)
                        .push_bind(now);
                });
                qb.build()
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| self.sql_err(e))?;
            }
        }
        tx.commit().await.map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    /// All stored community assignments as (node_id, community_id, label).
    pub async fn get_node_communities(
        &self,
    ) -> Result<Vec<(String, i64, Option<String>)>, AxError> {
        let rows = sqlx::query_as::<_, (String, i64, Option<String>)>(
            "SELECT node_id, community_id, community_label FROM node_communities",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(rows)
    }

    /// Remove all documentation nodes (edges cascade via FK). Used to refresh
    /// the markdown/doc layer on each index pass.
    pub async fn delete_doc_nodes(&self) -> Result<(), AxError> {
        sqlx::query("DELETE FROM nodes WHERE kind = 'doc' AND id NOT GLOB 'ax-replica/*'")
            .execute(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    /// Remove every node whose id starts with `prefix` and is not in `keep`
    /// (edges cascade via FK). Replica nodes are never touched.
    ///
    /// Used by passes that rewrite a whole id namespace, such as `contract:`,
    /// so ids an older run wrote and the current run no longer produces do
    /// not linger. Returns the number of nodes removed.
    pub async fn delete_nodes_with_prefix_except(
        &self,
        prefix: &str,
        keep: &std::collections::HashSet<String>,
    ) -> Result<usize, AxError> {
        let ids = sqlx::query_scalar::<_, String>(
            "SELECT id FROM nodes WHERE substr(id, 1, length(?1)) = ?1 \
             AND id NOT GLOB 'ax-replica/*'",
        )
        .bind(prefix)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        let stale: Vec<String> = ids.into_iter().filter(|id| !keep.contains(id)).collect();
        if stale.is_empty() {
            return Ok(0);
        }
        let mut tx = self.begin_write().await?;
        for id in &stale {
            sqlx::query("DELETE FROM nodes WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(|e| self.sql_err(e))?;
        }
        tx.commit().await.map_err(|e| self.sql_err(e))?;
        Ok(stale.len())
    }

    /// Node ids whose exact `qualified_name` or `name` equals `symbol`
    /// (excluding doc nodes). Used to link doc mentions to code symbols.
    pub async fn get_node_ids_by_symbol(
        &self,
        symbol: &str,
        limit: i64,
    ) -> Result<Vec<String>, AxError> {
        let rows = sqlx::query_scalar::<_, String>(
            "SELECT id FROM nodes WHERE kind != 'doc' AND (qualified_name = ? OR name = ?) LIMIT ?",
        )
        .bind(symbol)
        .bind(symbol)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(rows)
    }

    /// When communities were last computed (max computed_at), if ever.
    pub async fn communities_computed_at(&self) -> Result<Option<i64>, AxError> {
        let v: Option<i64> = sqlx::query_scalar("SELECT MAX(computed_at) FROM node_communities")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(v)
    }

    /// Append the include/exclude path predicates of `opts` (substring
    /// matches on `{col}`) so they apply before `LIMIT`.
    fn push_path_filters(
        sql: &mut String,
        binds: &mut Vec<String>,
        col: &str,
        opts: &SearchOptions,
    ) {
        if let Some(patterns) = opts.include_patterns.as_ref().filter(|p| !p.is_empty()) {
            let any = patterns
                .iter()
                .map(|_| format!("instr({col}, ?) > 0"))
                .collect::<Vec<_>>()
                .join(" OR ");
            sql.push_str(&format!(" AND ({any})"));
            binds.extend(patterns.iter().cloned());
        }
        if let Some(patterns) = &opts.exclude_patterns {
            for p in patterns {
                sql.push_str(&format!(" AND instr({col}, ?) = 0"));
                binds.push(p.clone());
            }
        }
    }

    pub async fn search_nodes(
        &self,
        query: &str,
        opts: &SearchOptions,
    ) -> Result<Vec<SearchResult>, AxError> {
        let limit = opts.limit.unwrap_or(50) as i64;
        let offset = opts.offset.unwrap_or(0) as i64;
        let kind_filter: Option<Vec<String>> = opts
            .kinds
            .as_ref()
            .map(|k| k.iter().map(|kind| kind.as_str().to_string()).collect());
        let lang_filter: Option<Vec<String>> = opts
            .languages
            .as_ref()
            .map(|l| l.iter().map(|lang| lang.as_str().to_string()).collect());

        // Whoever asks for namespaces by kind gets the part of every file.
        let mut once = String::new();
        let mut once_binds: Vec<String> = Vec::new();
        if kind_filter.is_none() {
            let mut same_files = String::new();
            Self::push_path_filters(&mut same_files, &mut once_binds, "part.file_path", opts);
            once = format!(" AND {}", one_part_per_namespace(&same_files));
        }

        let rows = if query.trim().is_empty() {
            let mut sql = String::from("SELECT * FROM nodes WHERE 1=1");
            let mut binds: Vec<String> = Vec::new();
            if let Some(kinds) = &kind_filter {
                let ph = kinds.iter().map(|_| "?").collect::<Vec<_>>().join(",");
                sql.push_str(&format!(" AND kind IN ({})", ph));
                binds.extend(kinds.clone());
            }
            if let Some(langs) = &lang_filter {
                let ph = langs.iter().map(|_| "?").collect::<Vec<_>>().join(",");
                sql.push_str(&format!(" AND language IN ({})", ph));
                binds.extend(langs.clone());
            }
            Self::push_path_filters(&mut sql, &mut binds, "file_path", opts);
            sql.push_str(" LIMIT ? OFFSET ?");
            // Safe: only `?` placeholder lists are appended; values are bound.
            let mut q = sqlx::query_as::<_, NodeRow>(sqlx::AssertSqlSafe(sql));
            for b in &binds {
                q = q.bind(b);
            }
            q.bind(limit)
                .bind(offset)
                .fetch_all(&self.pool)
                .await
                .map_err(|e| self.sql_err(e))?
        } else {
            let fts_limit = (limit * 5).max(100);
            let fts_query = build_fts_prefix_query(query);
            let mut rows: Vec<NodeRow> = if let Some(fts_q) = fts_query {
                let mut sql = String::from(
                    "SELECT n.* FROM nodes n JOIN nodes_fts fts ON n.rowid = fts.rowid WHERE nodes_fts MATCH ?",
                );
                let mut binds: Vec<String> = vec![fts_q];
                if let Some(kinds) = &kind_filter {
                    let ph = kinds.iter().map(|_| "?").collect::<Vec<_>>().join(",");
                    sql.push_str(&format!(" AND n.kind IN ({})", ph));
                    binds.extend(kinds.clone());
                }
                if let Some(langs) = &lang_filter {
                    let ph = langs.iter().map(|_| "?").collect::<Vec<_>>().join(",");
                    sql.push_str(&format!(" AND n.language IN ({})", ph));
                    binds.extend(langs.clone());
                }
                Self::push_path_filters(&mut sql, &mut binds, "n.file_path", opts);
                sql.push_str(&once);
                binds.extend(once_binds.iter().cloned());
                sql.push_str(" ORDER BY rank LIMIT ? OFFSET ?");
                // Safe: only `?` placeholder lists are appended; values are bound.
                let mut q = sqlx::query_as::<_, NodeRow>(sqlx::AssertSqlSafe(sql));
                for b in &binds {
                    q = q.bind(b);
                }
                q.bind(fts_limit)
                    .bind(offset)
                    .fetch_all(&self.pool)
                    .await
                    .map_err(|e| self.sql_err(e))?
            } else {
                Vec::new()
            };

            if rows.is_empty() && query.trim().len() >= 2 {
                let like = format!("%{}%", query.trim().to_lowercase());
                let mut sql = String::from(
                    "SELECT * FROM nodes n WHERE (lower(name) LIKE ? OR lower(qualified_name) LIKE ?)",
                );
                let mut binds: Vec<String> = vec![like.clone(), like];
                if let Some(kinds) = &kind_filter {
                    let ph = kinds.iter().map(|_| "?").collect::<Vec<_>>().join(",");
                    sql.push_str(&format!(" AND kind IN ({})", ph));
                    binds.extend(kinds.clone());
                }
                if let Some(langs) = &lang_filter {
                    let ph = langs.iter().map(|_| "?").collect::<Vec<_>>().join(",");
                    sql.push_str(&format!(" AND language IN ({})", ph));
                    binds.extend(langs.clone());
                }
                Self::push_path_filters(&mut sql, &mut binds, "file_path", opts);
                sql.push_str(&once);
                binds.extend(once_binds.iter().cloned());
                sql.push_str(" LIMIT ? OFFSET ?");
                // Safe: only `?` placeholder lists are appended; values are bound.
                let mut q = sqlx::query_as::<_, NodeRow>(sqlx::AssertSqlSafe(sql));
                for b in &binds {
                    q = q.bind(b);
                }
                rows = q
                    .bind(limit)
                    .bind(offset)
                    .fetch_all(&self.pool)
                    .await
                    .map_err(|e| self.sql_err(e))?;
            }

            rows
        };

        let mut results: Vec<SearchResult> = rows
            .into_iter()
            .map(|r| {
                let node = r.into_node();
                let score = score_node_for_query(query, &node);
                SearchResult {
                    node,
                    score,
                    highlights: None,
                }
            })
            .collect();

        // One predicate for every row, so the exact-name supplement below
        // honours the same kind, language and path filters as FTS/LIKE.
        let passes_filters = |node: &Node| -> bool {
            if let Some(kinds) = &opts.kinds {
                if !kinds.contains(&node.kind) {
                    return false;
                }
            }
            if let Some(langs) = &opts.languages {
                if !langs.contains(&node.language) {
                    return false;
                }
            }
            if let Some(patterns) = &opts.include_patterns {
                if !patterns.iter().any(|p| node.file_path.contains(p)) {
                    return false;
                }
            }
            if let Some(patterns) = &opts.exclude_patterns {
                if patterns.iter().any(|p| node.file_path.contains(p)) {
                    return false;
                }
            }
            true
        };

        results.retain(|r| passes_filters(&r.node));

        // CG: exact name supplement when FTS/LIKE returned candidates.
        if !query.trim().is_empty() && !results.is_empty() {
            let mut existing: std::collections::HashSet<String> =
                results.iter().map(|r| r.node.id.clone()).collect();
            let sql = format!("SELECT * FROM nodes n WHERE lower(name) = lower(?){once}");
            for term in query.split_whitespace().filter(|t| t.len() >= 2) {
                // Safe: `once` holds only `?` placeholders; values are bound.
                let mut q =
                    sqlx::query_as::<_, NodeRow>(sqlx::AssertSqlSafe(sql.clone())).bind(term);
                for b in &once_binds {
                    q = q.bind(b);
                }
                let exact = q.fetch_all(&self.pool).await.map_err(|e| self.sql_err(e))?;
                for node in exact.into_iter().map(NodeRow::into_node) {
                    if passes_filters(&node) && existing.insert(node.id.clone()) {
                        // The name asked for scores the same when it was no candidate above.
                        let score = if term == query.trim() {
                            score_node_for_query(query, &node)
                        } else {
                            1.0
                        };
                        results.push(SearchResult {
                            node,
                            score,
                            highlights: None,
                        });
                    }
                }
            }
        }

        // Stable sort: supplement rows keep their place among equal scores. A namespace goes after
        // the code with its score, because a lookup of one symbol takes the first row.
        results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| is_namespace(&a.node).cmp(&is_namespace(&b.node)))
        });

        if results.len() > limit as usize {
            results.truncate(limit as usize);
        }

        Ok(results)
    }

    pub async fn insert_unresolved_ref(&self, ref_: &UnresolvedReference) -> Result<(), AxError> {
        sqlx::query(
            r#"
            INSERT INTO unresolved_refs (from_node_id, reference_name, reference_kind, line, col, candidates, file_path, language)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&ref_.from_node_id)
        .bind(&ref_.reference_name)
        .bind(ref_.reference_kind.as_str())
        .bind(ref_.line)
        .bind(ref_.column)
        .bind(ref_.candidates.as_ref().map(|c| serde_json::to_string(c).unwrap_or_default()))
        .bind(ref_.file_path.as_deref().unwrap_or(""))
        .bind(ref_.language.map(|l| l.as_str()).unwrap_or("unknown"))
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    pub async fn insert_unresolved_refs(
        &self,
        refs: &[UnresolvedReference],
    ) -> Result<(), AxError> {
        if refs.is_empty() {
            return Ok(());
        }
        // 8 columns per row; 1000 rows = 8,000 binds per statement.
        const CHUNK: usize = 1000;
        let mut tx = self.begin_write().await?;
        for chunk in refs.chunks(CHUNK) {
            let mut qb = sqlx::QueryBuilder::new(
                "INSERT INTO unresolved_refs (from_node_id, reference_name, reference_kind, line, col, candidates, file_path, language) ",
            );
            qb.push_values(chunk, |mut b, ref_| {
                b.push_bind(&ref_.from_node_id)
                    .push_bind(&ref_.reference_name)
                    .push_bind(ref_.reference_kind.as_str())
                    .push_bind(ref_.line)
                    .push_bind(ref_.column)
                    .push_bind(
                        ref_.candidates
                            .as_ref()
                            .map(|c| serde_json::to_string(c).unwrap_or_default()),
                    )
                    .push_bind(ref_.file_path.as_deref().unwrap_or(""))
                    .push_bind(ref_.language.map(|l| l.as_str()).unwrap_or("unknown"));
            });
            qb.build()
                .execute(&mut *tx)
                .await
                .map_err(|e| self.sql_err(e))?;
        }
        tx.commit().await.map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    pub async fn get_unresolved_refs(&self) -> Result<Vec<UnresolvedReference>, AxError> {
        let rows = sqlx::query_as::<_, UnresolvedRefRow>("SELECT * FROM unresolved_refs")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().map(|r| r.into_ref()).collect())
    }

    pub async fn get_unresolved_refs_by_files(
        &self,
        files: &[String],
    ) -> Result<Vec<UnresolvedReference>, AxError> {
        if files.is_empty() {
            return Ok(vec![]);
        }
        let placeholders = files.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT * FROM unresolved_refs WHERE file_path IN ({})",
            placeholders
        );
        // Safe: only a `?` placeholder list is interpolated.
        let mut query = sqlx::query_as::<_, UnresolvedRefRow>(sqlx::AssertSqlSafe(sql));
        for f in files {
            query = query.bind(f);
        }
        let rows = query
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().map(|r| r.into_ref()).collect())
    }

    pub async fn delete_unresolved_ref(&self, ref_: &UnresolvedReference) -> Result<(), AxError> {
        sqlx::query(
            r#"
            DELETE FROM unresolved_refs
            WHERE from_node_id = ? AND reference_name = ? AND reference_kind = ?
              AND line = ? AND col = ? AND file_path = ?
            "#,
        )
        .bind(&ref_.from_node_id)
        .bind(&ref_.reference_name)
        .bind(ref_.reference_kind.as_str())
        .bind(ref_.line)
        .bind(ref_.column)
        .bind(ref_.file_path.as_deref().unwrap_or(""))
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    /// Delete many resolved references in one transaction.
    ///
    /// Deleting them one by one costs one commit (and one WAL append) per
    /// reference, which dominated indexing time on large projects.
    pub async fn delete_unresolved_refs_batch(
        &self,
        refs: &[UnresolvedReference],
    ) -> Result<(), AxError> {
        if refs.is_empty() {
            return Ok(());
        }
        let mut tx = self.begin_write().await?;
        for ref_ in refs {
            sqlx::query(
                r#"
                DELETE FROM unresolved_refs
                WHERE from_node_id = ? AND reference_name = ? AND reference_kind = ?
                  AND line = ? AND col = ? AND file_path = ?
                "#,
            )
            .bind(&ref_.from_node_id)
            .bind(&ref_.reference_name)
            .bind(ref_.reference_kind.as_str())
            .bind(ref_.line)
            .bind(ref_.column)
            .bind(ref_.file_path.as_deref().unwrap_or(""))
            .execute(&mut *tx)
            .await
            .map_err(|e| self.sql_err(e))?;
        }
        tx.commit().await.map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    pub async fn count_unresolved_refs(&self) -> Result<i64, AxError> {
        sqlx::query_scalar("SELECT COUNT(*) FROM unresolved_refs")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))
    }
    pub async fn clear_unresolved_refs(&self) -> Result<(), AxError> {
        sqlx::query("DELETE FROM unresolved_refs WHERE from_node_id NOT GLOB 'ax-replica/*'")
            .execute(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    /// Rows whose `from_node_id` no longer exists in `nodes`.
    pub async fn prune_orphan_unresolved_refs(&self) -> Result<u64, AxError> {
        let result = sqlx::query(
            "DELETE FROM unresolved_refs WHERE from_node_id NOT IN (SELECT id FROM nodes)",
        )
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(result.rows_affected())
    }

    /// Rows for files removed from the index.
    pub async fn prune_stale_file_unresolved_refs(&self) -> Result<u64, AxError> {
        let result = sqlx::query(
            "DELETE FROM unresolved_refs WHERE file_path != '' AND file_path NOT IN (SELECT path FROM files)",
        )
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(result.rows_affected())
    }

    /// Full generic call text captured before callee normalization (e.g. `AddSingleton<T>`).
    pub async fn prune_malformed_call_unresolved_refs(&self) -> Result<u64, AxError> {
        let result = sqlx::query(
            "DELETE FROM unresolved_refs WHERE from_node_id NOT GLOB 'ax-replica/*' AND reference_kind = 'calls' AND reference_name LIKE '%<%'",
        )
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(result.rows_affected())
    }

    /// Known library / framework calls that cannot resolve to indexed symbols.
    pub async fn prune_external_call_unresolved_refs(&self) -> Result<u64, AxError> {
        const EXTERNAL: &[&str] = &[
            "AddSingleton",
            "AddScoped",
            "AddTransient",
            "AddMediatR",
            "RegisterServicesFromAssembly",
            "GetExecutingAssembly",
            "AddControllers",
            "AddDbContext",
            "AddAutoMapper",
            "AddHttpClient",
            "AddMemoryCache",
            "AddStackExchangeRedisCache",
            "AddAuthentication",
            "AddAuthorization",
            "AddCors",
            "AddSwaggerGen",
            "UseAuthentication",
            "UseAuthorization",
            "UseRouting",
            "UseEndpoints",
            "UseSwagger",
            "UseSwaggerUI",
            "MapControllers",
            "MapGet",
            "MapPost",
            "Configure",
            "ConfigureServices",
            "ConfigureAppConfiguration",
            "Build",
            "Run",
            "RunAsync",
            "CreateBuilder",
            "CreateDefaultBuilder",
            "AddMvc",
            "AddRazorPages",
            "AddSignalR",
            "AddHealthChecks",
            "AddLogging",
            "AddOptions",
            "Bind",
            "GetService",
            "GetRequiredService",
            "GetServices",
            "Console",
            "WriteLine",
            "ToString",
            "Equals",
            "GetHashCode",
            "GetType",
        ];
        let placeholders = EXTERNAL.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "DELETE FROM unresolved_refs WHERE from_node_id NOT GLOB 'ax-replica/*' AND reference_kind = 'calls' AND reference_name IN ({placeholders})"
        );
        // Safe: only a `?` placeholder list is interpolated.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for name in EXTERNAL {
            query = query.bind(*name);
        }
        let result = query
            .execute(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(result.rows_affected())
    }

    pub async fn get_stats(&self) -> Result<GraphStats, AxError> {
        let node_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        let edge_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM edges")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        let file_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM files")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;

        let nodes_by_kind = self.count_grouped("nodes", "kind").await?;
        let edges_by_kind = self.count_grouped("edges", "kind").await?;
        let docs_by_extension = self.count_doc_extensions().await?;
        let files_by_language = self.count_grouped("files", "language").await?;

        let last_updated: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(updated_at), 0) FROM nodes")
                .fetch_one(&self.pool)
                .await
                .map_err(|e| self.sql_err(e))?;

        let unresolved_ref_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM unresolved_refs")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;

        let resolution_total = self.parse_metadata_u32("resolution_total").await?;
        let resolution_resolved = self.parse_metadata_u32("resolution_resolved").await?;
        let resolution_unresolved = self.parse_metadata_u32("resolution_unresolved").await?;

        let (source_stored_files, source_expected_files) = self.source_store_coverage().await?;
        let last_checked = self.last_index_check().await?;

        // Logical database size as SQLite sees it (includes pages still in the WAL).
        let db_size_bytes: i64 = sqlx::query_scalar(
            "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;

        Ok(GraphStats {
            node_count,
            edge_count,
            file_count,
            nodes_by_kind,
            edges_by_kind,
            docs_by_extension,
            files_by_language,
            source_stored_files,
            source_expected_files,
            db_size_bytes,
            last_updated,
            last_checked,
            unresolved_ref_count: Some(unresolved_ref_count),
            resolution_total,
            resolution_resolved,
            resolution_unresolved,
        })
    }

    async fn count_grouped(
        &self,
        table: &'static str,
        column: &'static str,
    ) -> Result<HashMap<String, i64>, AxError> {
        let sql = format!(
            "SELECT {}, COUNT(*) as cnt FROM {} GROUP BY {}",
            column, table, column
        );
        // Safe: table and column are `'static` identifiers chosen by the caller.
        let rows: Vec<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().collect())
    }

    /// Doc nodes per lower-cased extension, taken from the last dot of the
    /// file name (not of the whole path); `(no ext)` when the name has none
    /// or is a dotfile such as `.env`.
    pub async fn count_doc_extensions(&self) -> Result<HashMap<String, i64>, AxError> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT file_path, COUNT(*) FROM nodes WHERE kind = 'doc' GROUP BY file_path",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        let mut out: HashMap<String, i64> = HashMap::new();
        for (path, count) in rows {
            let ext = std::path::Path::new(&path)
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_else(|| "(no ext)".to_string());
            *out.entry(ext).or_default() += count;
        }
        Ok(out)
    }

    pub async fn get_last_indexed_at(&self) -> Result<i64, AxError> {
        let result: Option<i64> = sqlx::query_scalar("SELECT MAX(indexed_at) FROM files")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(result.unwrap_or(0))
    }

    async fn parse_metadata_u32(&self, key: &str) -> Result<Option<u32>, AxError> {
        match self.get_metadata(key).await? {
            Some(v) => Ok(v.parse().ok()),
            None => Ok(None),
        }
    }

    pub async fn set_metadata(&self, key: &str, value: &str) -> Result<(), AxError> {
        let now = now_ms();
        sqlx::query(
            "INSERT INTO project_metadata (key, value, updated_at) VALUES (?, ?, ?) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    pub async fn get_metadata(&self, key: &str) -> Result<Option<String>, AxError> {
        let result: Option<String> =
            sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = ?")
                .bind(key)
                .fetch_optional(&self.pool)
                .await
                .map_err(|e| self.sql_err(e))?;
        Ok(result)
    }

    pub async fn set_project_name_tokens(&self, tokens: &[String]) -> Result<(), AxError> {
        self.set_metadata(
            "project_name_tokens",
            &serde_json::to_string(tokens).unwrap_or_default(),
        )
        .await
    }

    pub async fn get_project_name_tokens(&self) -> Result<Vec<String>, AxError> {
        match self.get_metadata("project_name_tokens").await? {
            Some(v) => Ok(serde_json::from_str(&v).unwrap_or_else(|_| vec![])),
            None => Ok(vec![]),
        }
    }

    pub async fn get_all_files(&self) -> Result<Vec<FileRecord>, AxError> {
        let rows = sqlx::query_as::<_, FileRow>("SELECT * FROM files ORDER BY path")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.sql_err(e))?;
        Ok(rows.into_iter().map(|r| r.into_file()).collect())
    }

    /// Delete the local graph (replicated rows stay) in one transaction, so
    /// a failure or an interrupted run never leaves `files` rows, with their
    /// content hashes, next to an emptied graph.
    pub async fn clear_all(&self) -> Result<(), AxError> {
        let mut tx = self.begin_write().await?;
        for sql in [
            "DELETE FROM edges WHERE source NOT GLOB 'ax-replica/*'",
            "DELETE FROM unresolved_refs WHERE from_node_id NOT GLOB 'ax-replica/*'",
            "DELETE FROM nodes WHERE id NOT GLOB 'ax-replica/*'",
            "DELETE FROM files WHERE path NOT GLOB 'ax-replica/*'",
            "DELETE FROM file_contents WHERE path NOT GLOB 'ax-replica/*'",
        ] {
            sqlx::query(sql)
                .execute(&mut *tx)
                .await
                .map_err(|e| self.sql_err(e))?;
        }
        tx.commit().await.map_err(|e| self.sql_err(e))?;
        Ok(())
    }

    pub async fn get_top_route_file(&self) -> Result<Option<String>, AxError> {
        let result: Option<String> = sqlx::query_scalar(
            "SELECT file_path FROM nodes WHERE kind = 'route' GROUP BY file_path ORDER BY COUNT(*) DESC LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(result)
    }

    pub async fn get_routing_manifest(&self) -> Result<Vec<(String, String)>, AxError> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT name, file_path FROM nodes WHERE kind = 'route' ORDER BY file_path, name",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.sql_err(e))?;
        Ok(rows)
    }
}

fn score_node_for_query(query: &str, node: &Node) -> f64 {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return 1.0;
    }
    let name = node.name.to_lowercase();
    let qual = node.qualified_name.to_lowercase();
    if name == q {
        return 10.0;
    }
    if qual == q {
        return 9.0;
    }
    if name.starts_with(&q) {
        return 5.0;
    }
    if name.contains(&q) {
        return 2.5;
    }
    if qual.contains(&q) {
        return 1.5;
    }
    term_coverage_score(
        query,
        &TermFields {
            name: &node.name,
            qualified_name: &node.qualified_name,
            docstring: node.docstring.as_deref(),
            signature: node.signature.as_deref(),
            is_data: matches!(
                node.language,
                Language::Yaml | Language::Xml | Language::Properties
            ),
        },
    )
}

pub(crate) struct TermFields<'a> {
    pub name: &'a str,
    pub qualified_name: &'a str,
    pub docstring: Option<&'a str>,
    pub signature: Option<&'a str>,
    /// Config/data line (YAML, XML, properties) rather than code.
    pub is_data: bool,
}

const QUESTION_STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "be", "by", "did", "do", "does", "for", "from", "get", "gets", "how",
    "in", "is", "it", "of", "on", "or", "the", "this", "that", "to", "was", "what", "when",
    "where", "which", "who", "why", "with", "work", "works",
];

fn raw_terms(query: &str) -> Vec<String> {
    query
        .replace("::", " ")
        .split_whitespace()
        .map(|t| {
            t.trim_matches(|c: char| !c.is_alphanumeric() && c != '_')
                .to_lowercase()
        })
        .filter(|t| !t.is_empty())
        .collect()
}

/// Crude suffix stem so `logged`/`logs` and `savings`/`saved` meet on one prefix.
fn stem(word: &str) -> String {
    if !word.chars().all(|c| c.is_ascii_alphabetic()) {
        return word.to_string();
    }
    let mut w = word.to_string();
    for suffix in ["ings", "ing", "ed", "es", "s"] {
        if w.len() >= suffix.len() + 3 && w.ends_with(suffix) {
            w.truncate(w.len() - suffix.len());
            break;
        }
    }
    let bytes = w.as_bytes();
    let n = bytes.len();
    if n >= 4 && bytes[n - 1] == bytes[n - 2] && !b"aeiou".contains(&bytes[n - 1]) {
        w.pop();
    }
    w
}

/// Stemmed, deduplicated query terms without question filler words.
pub(crate) fn content_terms(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for term in raw_terms(query) {
        if term.len() < 2 || QUESTION_STOPWORDS.contains(&term.as_str()) {
            continue;
        }
        let stemmed = stem(&term);
        if !out.contains(&stemmed) {
            out.push(stemmed);
        }
    }
    out
}

/// Score in [1, 4) for a multi-term query by the share of content terms found
/// in the symbol's name, qualified name, docstring and signature. Stays under
/// the name-prefix tier (5.0) so exact-name hits keep winning.
pub(crate) fn term_coverage_score(query: &str, fields: &TermFields<'_>) -> f64 {
    let terms = content_terms(query);
    if terms.len() < 2 {
        return 1.0;
    }
    let haystack = format!(
        "{} {} {} {}",
        fields.name,
        fields.qualified_name,
        fields.docstring.unwrap_or(""),
        fields.signature.unwrap_or("")
    )
    .to_lowercase();
    let matched = terms
        .iter()
        .filter(|t| haystack.contains(t.as_str()))
        .count();
    let coverage = 3.0 * matched as f64 / terms.len() as f64;
    let weight = if fields.is_data { 0.4 } else { 1.0 };
    1.0 + coverage * weight
}

fn build_fts_prefix_query(text: &str) -> Option<String> {
    let content = content_terms(text);
    if !content.is_empty() {
        let joined = content
            .iter()
            .map(|term| format!("\"{}\"*", term.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" OR ");
        return Some(joined);
    }
    let fts_query = text
        .replace("::", " ")
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '*' | '(' | ')' | ':' | '^'))
        .collect::<String>()
        .split_whitespace()
        .filter(|term| {
            !term.is_empty()
                && !matches!(term.to_uppercase().as_str(), "AND" | "OR" | "NOT" | "NEAR")
        })
        .map(|term| format!("\"{}\"*", term))
        .collect::<Vec<_>>()
        .join(" OR ");
    if fts_query.is_empty() {
        None
    } else {
        Some(fts_query)
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(sqlx::FromRow)]
struct NodeRow {
    id: String,
    kind: String,
    name: String,
    qualified_name: String,
    file_path: String,
    language: String,
    start_line: i32,
    end_line: i32,
    start_column: i32,
    end_column: i32,
    docstring: Option<String>,
    signature: Option<String>,
    visibility: Option<String>,
    is_exported: Option<bool>,
    is_async: Option<bool>,
    is_static: Option<bool>,
    is_abstract: Option<bool>,
    decorators: Option<String>,
    type_parameters: Option<String>,
    return_type: Option<String>,
    updated_at: i64,
}

impl NodeRow {
    fn into_node(self) -> Node {
        Node {
            id: self.id,
            kind: NodeKind::parse(&self.kind).unwrap_or(NodeKind::Variable),
            name: self.name,
            qualified_name: self.qualified_name,
            file_path: self.file_path,
            language: Language::parse(&self.language).unwrap_or(Language::Unknown),
            start_line: self.start_line,
            end_line: self.end_line,
            start_column: self.start_column,
            end_column: self.end_column,
            docstring: self.docstring,
            signature: self.signature,
            visibility: self.visibility.as_ref().and_then(|v| match v.as_str() {
                "public" => Some(Visibility::Public),
                "private" => Some(Visibility::Private),
                "protected" => Some(Visibility::Protected),
                "internal" => Some(Visibility::Internal),
                _ => None,
            }),
            is_exported: self.is_exported,
            is_async: self.is_async,
            is_static: self.is_static,
            is_abstract: self.is_abstract,
            decorators: self.decorators.and_then(|d| serde_json::from_str(&d).ok()),
            type_parameters: self
                .type_parameters
                .and_then(|t| serde_json::from_str(&t).ok()),
            return_type: self.return_type,
            updated_at: self.updated_at,
        }
    }
}

#[derive(sqlx::FromRow)]
struct EdgeRow {
    source: String,
    target: String,
    kind: String,
    metadata: Option<String>,
    line: Option<i32>,
    col: Option<i32>,
    provenance: Option<String>,
    confidence: Option<String>,
}

impl EdgeRow {
    fn into_edge(self) -> Edge {
        let provenance = self.provenance.as_ref().and_then(|p| match p.as_str() {
            "tree-sitter" => Some(Provenance::TreeSitter),
            "scip" => Some(Provenance::Scip),
            "heuristic" => Some(Provenance::Heuristic),
            "lsp" => Some(Provenance::Lsp),
            _ => None,
        });
        // Prefer the stored value; older rows written before v11 fall back to a
        // provenance-derived confidence so downstream consumers always see one.
        let confidence = self
            .confidence
            .as_ref()
            .and_then(|c| EdgeConfidence::parse(c))
            .or_else(|| EdgeConfidence::from_provenance(provenance));
        Edge {
            source: self.source,
            target: self.target,
            kind: EdgeKind::parse(&self.kind).unwrap_or(EdgeKind::References),
            metadata: self.metadata.and_then(|m| serde_json::from_str(&m).ok()),
            line: self.line,
            column: self.col,
            provenance,
            confidence,
        }
    }
}

/// Serialize an edge's confidence for storage, deriving from provenance when
/// the edge itself did not carry an explicit value.
fn edge_confidence_str(edge: &Edge) -> Option<&'static str> {
    edge.confidence
        .or_else(|| EdgeConfidence::from_provenance(edge.provenance))
        .map(|c| c.as_str())
}

#[derive(sqlx::FromRow)]
struct UnresolvedRefRow {
    from_node_id: String,
    reference_name: String,
    reference_kind: String,
    line: i32,
    col: i32,
    candidates: Option<String>,
    file_path: String,
    language: String,
}

impl UnresolvedRefRow {
    fn into_ref(self) -> UnresolvedReference {
        UnresolvedReference {
            from_node_id: self.from_node_id,
            reference_name: self.reference_name,
            reference_kind: ReferenceKind::parse(&self.reference_kind)
                .unwrap_or(ReferenceKind::References),
            line: self.line,
            column: self.col,
            file_path: Some(self.file_path),
            language: Language::parse(&self.language),
            candidates: self.candidates.and_then(|c| serde_json::from_str(&c).ok()),
        }
    }
}

/// Joined view of an indexed file and its stored source.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SourceLookup {
    /// `files.content_hash` — the hash the graph's line numbers belong to.
    pub indexed_hash: String,
    /// `files.size` — used to explain a missing row as "over the store cap".
    pub indexed_size: i64,
    /// `file_contents.content_hash`, absent when nothing is stored.
    pub stored_hash: Option<String>,
    pub stored_content: Option<String>,
}

impl SourceLookup {
    /// True when stored text exists and provably matches the indexed graph.
    pub fn is_fresh(&self) -> bool {
        match (&self.stored_hash, &self.stored_content) {
            (Some(h), Some(_)) => !self.indexed_hash.is_empty() && h == &self.indexed_hash,
            _ => false,
        }
    }
}

/// A row of the source store (schema v17).
///
/// `content_hash` is the hash of `content` as of indexing. Callers must compare
/// it against `files.content_hash` before trusting the text.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StoredContent {
    pub path: String,
    pub content_hash: String,
    pub content: String,
    pub byte_len: i64,
}

#[derive(sqlx::FromRow)]
struct FileRow {
    path: String,
    content_hash: String,
    language: String,
    size: i64,
    modified_at: i64,
    indexed_at: i64,
    node_count: Option<i64>,
    errors: Option<String>,
}

impl FileRow {
    fn into_file(self) -> FileRecord {
        FileRecord {
            path: self.path,
            content_hash: self.content_hash,
            language: Language::parse(&self.language).unwrap_or(Language::Unknown),
            size: self.size,
            modified_at: self.modified_at,
            indexed_at: self.indexed_at,
            node_count: self.node_count.unwrap_or(0),
            errors: self.errors.and_then(|e| serde_json::from_str(&e).ok()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{build_fts_prefix_query, content_terms, term_coverage_score, TermFields};

    fn fields<'a>(name: &'a str, doc: Option<&'a str>, is_data: bool) -> TermFields<'a> {
        TermFields {
            name,
            qualified_name: name,
            docstring: doc,
            signature: None,
            is_data,
        }
    }

    #[test]
    fn content_terms_drop_stopwords_and_stem() {
        assert_eq!(
            content_terms("How does token savings get logged?"),
            vec!["token", "sav", "log"]
        );
    }

    #[test]
    fn fts_query_skips_stopwords_when_content_terms_exist() {
        let q = build_fts_prefix_query("how does token savings get logged").unwrap();
        assert!(
            !q.contains("\"how\"") && !q.contains("\"does\"") && !q.contains("\"get\""),
            "{q}"
        );
        assert!(
            q.contains("\"token\"*") && q.contains("\"sav\"*") && q.contains("\"log\"*"),
            "{q}"
        );
    }

    #[test]
    fn fts_query_keeps_a_stopword_only_query() {
        assert!(build_fts_prefix_query("get").unwrap().contains("\"get\"*"));
    }

    #[test]
    fn docstring_coverage_beats_single_name_term() {
        let query = "how does token savings get logged";
        let documented = term_coverage_score(
            query,
            &fields(
                "run_and_wrap_tool",
                Some("Logs the call with its token savings estimate."),
                false,
            ),
        );
        let one_term = term_coverage_score(query, &fields("chars_per_token", None, false));
        assert!(
            documented > one_term,
            "documented={documented} one_term={one_term}"
        );
    }

    #[test]
    fn data_file_line_ranks_below_code_with_same_coverage() {
        let query = "how does token savings get logged";
        let yaml = term_coverage_score(
            query,
            &fields("prompt: How does token savings get logged?", None, true),
        );
        let code = term_coverage_score(
            query,
            &fields(
                "record_call",
                Some("Log token savings for one call."),
                false,
            ),
        );
        assert!(code > yaml, "code={code} yaml={yaml}");
    }

    #[test]
    fn coverage_score_stays_below_prefix_tier() {
        let s = term_coverage_score(
            "token savings",
            &fields("token_savings_total", Some("token savings"), false),
        );
        assert!(s < 5.0 && s > 1.0, "{s}");
    }

    #[test]
    fn no_overlap_scores_baseline() {
        assert_eq!(
            term_coverage_score("token savings", &fields("parse_yaml", None, false)),
            1.0
        );
    }

    #[test]
    fn fts_prefix_splits_rust_qualifier() {
        let q = build_fts_prefix_query("stage_apply::run").unwrap();
        assert!(q.contains("\"stage_apply\"*"));
        assert!(q.contains("\"run\"*"));
    }
}

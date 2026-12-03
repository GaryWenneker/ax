//! The force-directed graph of the Architecture map: the top nodes by degree
//! with their communities and the edges between them. Written anew from the
//! Command Center graph API (`crates/ax-web/src/queries.rs`, read only) so the
//! headless admin can draw the same graph through `ax_graph`.

pub mod domain;
pub mod domain_auto;
pub mod export;
pub mod tracker;

use serde::Serialize;
use sqlx::SqlitePool;

#[derive(Serialize)]
pub struct GraphNode {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub file_path: String,
    pub community_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub community_label: Option<String>,
    pub degree: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
}

#[derive(Serialize)]
pub struct GraphEdge {
    pub source: String,
    pub target: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct GraphSystem {
    pub origin: String,
    pub node_count: i64,
}

#[derive(Serialize)]
pub struct GraphPayload {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub total_nodes: i64,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub palette: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub systems: Vec<GraphSystem>,
}

/// Build a force-directed graph payload: the top-`limit` nodes by degree
/// (excluding structural `contains` edges) plus the edges between them.
/// Community ids come from the persisted `node_communities` table.
/// The nodes in `ids` (in that order) and every semantic edge that touches one of them.
pub async fn get_graph_for_ids(pool: &SqlitePool, ids: &[String]) -> anyhow::Result<GraphPayload> {
    if ids.is_empty() {
        return Ok(GraphPayload {
            nodes: Vec::new(),
            edges: Vec::new(),
            total_nodes: 0,
            truncated: false,
            palette: None,
            systems: Vec::new(),
        });
    }
    // One JSON parameter instead of one per id: no SQLite variable limit.
    let ids_json = serde_json::to_string(ids)?;
    let query = sqlx::query_as::<_, (String, String, String, String, Option<i64>, Option<String>)>(
        "SELECT n.id, n.name, n.kind, n.file_path, nc.community_id, nc.community_label \
         FROM nodes n LEFT JOIN node_communities nc ON nc.node_id = n.id \
         WHERE n.id IN (SELECT value FROM json_each(?1))",
    )
    .bind(&ids_json);
    let mut node_rows = query.fetch_all(pool).await?;
    let order: std::collections::HashMap<&str, usize> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    node_rows.sort_by_key(|r| order.get(r.0.as_str()).copied().unwrap_or(usize::MAX));

    let nodes: Vec<GraphNode> = node_rows
        .into_iter()
        .map(
            |(id, name, kind, file_path, community_id, community_label)| GraphNode {
                id,
                name,
                kind,
                file_path,
                community_id: community_id.unwrap_or(-1),
                community_label,
                degree: 0,
                shared: false,
                selected: false,
            },
        )
        .collect();
    if nodes.is_empty() {
        return Ok(GraphPayload {
            nodes,
            edges: Vec::new(),
            total_nodes: 0,
            truncated: false,
            palette: None,
            systems: Vec::new(),
        });
    }

    let found = node_ids_json(&nodes)?;
    // Edges that touch a selected node: those leaving it, then those entering
    // it from outside the set (so an edge inside the set is listed once).
    let edge_rows = sqlx::query_as::<_, (String, String, String, Option<String>)>(
        "SELECT source, target, kind, confidence FROM edges \
         WHERE kind != 'contains' AND source IN (SELECT value FROM json_each(?1)) \
         UNION ALL \
         SELECT source, target, kind, confidence FROM edges \
         WHERE kind != 'contains' AND target IN (SELECT value FROM json_each(?1)) \
         AND source NOT IN (SELECT value FROM json_each(?1))",
    )
    .bind(&found)
    .fetch_all(pool)
    .await?;
    let edges: Vec<GraphEdge> = edge_rows
        .into_iter()
        .map(|(source, target, kind, confidence)| GraphEdge {
            source,
            target,
            kind,
            confidence,
        })
        .collect();
    let total_nodes = nodes.len() as i64;
    Ok(GraphPayload {
        nodes,
        edges,
        total_nodes,
        truncated: false,
        palette: None,
        systems: Vec::new(),
    })
}

/// The ids of `nodes` as one JSON array, for `json_each(?)`.
fn node_ids_json(nodes: &[GraphNode]) -> anyhow::Result<String> {
    let ids: Vec<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    Ok(serde_json::to_string(&ids)?)
}

/// The GLOB operator and its bound pattern for `origin`. Only the `'static`
/// operator is interpolated into SQL; dynamic filters elsewhere in this module add
/// literal clauses with `?` placeholders, so their `AssertSqlSafe` wraps are safe.
fn graph_scope(origin: &str) -> anyhow::Result<(&'static str, String)> {
    if origin.is_empty() {
        return Ok(("NOT GLOB", "ax-replica/*".to_string()));
    }
    if ax_db::replication::valid_id(origin) {
        return Ok(("GLOB", format!("ax-replica/{origin}/*")));
    }
    anyhow::bail!("invalid graph origin");
}

fn shown_path(path: &str, origin: &str) -> String {
    if origin.is_empty() {
        return path.to_string();
    }
    path.strip_prefix(&format!("ax-replica/{origin}/"))
        .unwrap_or(path)
        .to_string()
}

async fn graph_systems(pool: &SqlitePool) -> anyhow::Result<Vec<GraphSystem>> {
    let rows = sqlx::query_as::<_, (String, i64)>(
        "SELECT CASE
            WHEN id GLOB 'ax-replica/*' AND instr(substr(id, 12), '/') > 1
            THEN substr(id, 12, instr(substr(id, 12), '/') - 1)
            ELSE ''
         END, COUNT(*)
         FROM nodes GROUP BY 1 ORDER BY 1",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(origin, node_count)| GraphSystem { origin, node_count })
        .collect())
}

pub async fn get_graph(
    pool: &SqlitePool,
    limit: i64,
    origin: &str,
) -> anyhow::Result<GraphPayload> {
    let (op, pattern) = graph_scope(origin)?;
    let systems = graph_systems(pool).await?;
    let total_nodes: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM nodes WHERE id {op} ?"
    )))
    .bind(&pattern)
    .fetch_one(pool)
    .await?;

    let node_rows = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            String,
            Option<i64>,
            Option<String>,
            i64,
        ),
    >(sqlx::AssertSqlSafe(format!(
        r#"
        WITH deg AS (
            SELECT id, SUM(cnt) AS degree FROM (
                SELECT source AS id, COUNT(*) AS cnt FROM edges
                WHERE kind != 'contains' AND source {op} ? AND target {op} ?
                GROUP BY source
                UNION ALL
                SELECT target AS id, COUNT(*) AS cnt FROM edges
                WHERE kind != 'contains' AND source {op} ? AND target {op} ?
                GROUP BY target
            ) GROUP BY id
        )
        SELECT n.id, n.name, n.kind, n.file_path,
               nc.community_id, nc.community_label,
               COALESCE(deg.degree, 0) AS degree
        FROM nodes n
        LEFT JOIN node_communities nc ON nc.node_id = n.id
        LEFT JOIN deg ON deg.id = n.id
        WHERE n.id {op} ?
        ORDER BY degree DESC, n.name ASC
        LIMIT ?
        "#
    )))
    .bind(&pattern)
    .bind(&pattern)
    .bind(&pattern)
    .bind(&pattern)
    .bind(&pattern)
    .bind(limit)
    .fetch_all(pool)
    .await?;

    let nodes: Vec<GraphNode> = node_rows
        .into_iter()
        .map(
            |(id, name, kind, file_path, community_id, community_label, degree)| GraphNode {
                id,
                name,
                kind,
                file_path: shown_path(&file_path, origin),
                community_id: community_id.unwrap_or(-1),
                community_label,
                degree,
                shared: false,
                selected: false,
            },
        )
        .collect();

    let truncated = total_nodes > nodes.len() as i64;

    if nodes.is_empty() {
        return Ok(GraphPayload {
            nodes,
            edges: Vec::new(),
            total_nodes,
            truncated,
            palette: None,
            systems,
        });
    }

    // Only edges with both ends in the selected node set, filtered in SQL.
    // The edges of each selected source come from the source index; the unary
    // `+` keeps SQLite from probing every source × target pair instead.
    let selected = node_ids_json(&nodes)?;
    let edge_rows = sqlx::query_as::<_, (String, String, String, Option<String>)>(
        "SELECT source, target, kind, confidence FROM edges \
         WHERE kind != 'contains' \
         AND source IN (SELECT value FROM json_each(?1)) \
         AND +target IN (SELECT value FROM json_each(?1))",
    )
    .bind(&selected)
    .fetch_all(pool)
    .await?;

    let edges: Vec<GraphEdge> = edge_rows
        .into_iter()
        .map(|(source, target, kind, confidence)| GraphEdge {
            source,
            target,
            kind,
            confidence,
        })
        .collect();

    Ok(GraphPayload {
        nodes,
        edges,
        total_nodes,
        truncated,
        palette: None,
        systems,
    })
}

// ---- ax_graph ---------------------------------------------------------------

use ax_core::Ax;
use serde_json::{json, Value};

/// Nodes the map loads by default, and at most (the Command Center limits).
const DEFAULT_LIMIT: i64 = 600;
const MAX_LIMIT: i64 = 3_000;
/// Nodes the live merge asks for at most.
const RECENT_MAX: i64 = 200;

fn limit_of(params: &Value) -> i64 {
    params
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(DEFAULT_LIMIT)
        .clamp(1, MAX_LIMIT)
}

fn origin_of(params: &Value) -> String {
    params
        .get("origin")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn tracker_key(ax: &Ax) -> std::path::PathBuf {
    ax.project_root().join(".ax").join("ax.db")
}

fn to_value(payload: &GraphPayload) -> Result<Value, String> {
    serde_json::to_value(payload).map_err(|e| e.to_string())
}

/// Lines of context around a symbol in the detail source, and the most lines sent.
const SOURCE_CONTEXT: i64 = 3;
const SOURCE_MAX_LINES: i64 = 500;

/// The detail blade of one node: its row, up to 50 callers and callees, and
/// its source slice from the source store (the Command Center read the file).
async fn node_detail(ax: &Ax, id: &str) -> Result<Value, String> {
    type Row = (
        String,
        String,
        String,
        String,
        String,
        String,
        i64,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        i64,
        i64,
    );
    let pool = ax.db_pool();
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, kind, name, qualified_name, file_path, language,
                start_line, end_line, signature, docstring, visibility, is_exported, is_async
         FROM nodes WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some(r) = row else {
        return Err(format!("node {id} is not in the index"));
    };
    let edges = |sql: &'static str| async move {
        sqlx::query_as::<_, (String, String, String, String, i64, String, Option<String>)>(sql)
            .bind(id)
            .fetch_all(pool)
            .await
            .map(|rows| {
                rows.into_iter()
                    .map(|e| {
                        json!({
                            "id": e.0, "kind": e.1, "name": e.2, "file_path": e.3,
                            "start_line": e.4, "edge_kind": e.5, "edge_confidence": e.6,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .map_err(|e| e.to_string())
    };
    let callers = edges(
        "SELECT n.id, n.kind, n.name, n.file_path, n.start_line, e.kind, e.confidence
         FROM edges e JOIN nodes n ON n.id = e.source
         WHERE e.target = ? ORDER BY n.name LIMIT 50",
    )
    .await?;
    let callees = edges(
        "SELECT n.id, n.kind, n.name, n.file_path, n.start_line, e.kind, e.confidence
         FROM edges e JOIN nodes n ON n.id = e.target
         WHERE e.source = ? ORDER BY n.name LIMIT 50",
    )
    .await?;

    let resolved = ax_context::source_store::resolve_source(ax.queries(), &r.4)
        .await
        .map_err(|e| e.to_string())?;
    let source = match &resolved {
        ax_context::source_store::ResolvedSource::Fresh(text)
        | ax_context::source_store::ResolvedSource::Stale(text) => {
            let lines: Vec<&str> = text.lines().collect();
            let total = lines.len() as i64;
            let start = r.6.max(1);
            let end = r.7.max(start);
            let from = start.saturating_sub(SOURCE_CONTEXT).max(1);
            let to = end
                .saturating_add(SOURCE_CONTEXT)
                .min(total)
                .min(from.saturating_add(SOURCE_MAX_LINES - 1));
            let slice: Vec<Value> = lines
                .iter()
                .enumerate()
                .skip((from - 1) as usize)
                .take((to - from + 1).max(0) as usize)
                .map(|(i, l)| json!({ "no": (i + 1) as i64, "text": l }))
                .collect();
            json!({ "path": r.4, "from": from, "to": to, "total_lines": total, "lines": slice })
        }
        other => json!({
            "error": ax_context::source_store::unavailable_reason(other, &r.4).unwrap_or_default()
        }),
    };
    Ok(json!({
        "node": {
            "id": r.0, "kind": r.1, "name": r.2, "qualified_name": r.3, "file_path": r.4,
            "language": r.5, "start_line": r.6, "end_line": r.7, "signature": r.8,
            "docstring": r.9, "visibility": r.10, "is_exported": r.11, "is_async": r.12,
        },
        "callers": callers,
        "callees": callees,
        "source": source,
    }))
}

/// `ax_graph`: the force-directed graph of the Architecture map.
///
/// - `slice` (default): the top `limit` nodes by degree and the edges between
///   them, with community ids. Computes communities first when none exist or
///   when `recompute` is true.
/// - `as_of`: the nodes valid at `at` (unix ms) from graph history.
/// - `recent`: nodes created after `since` (unix ms) and their edges, for the
///   live merge.
/// - `domain`: the business-domain overlay: `.ax/domain-graph.json` when it
///   holds flows, else the one ax builds from the index (`domain_auto`).
/// - `export`: the `slice` rendered as `format` text.
/// - `node`: one node's detail (row, callers, callees, source slice).
pub async fn tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("slice");
    match action {
        "slice" => {
            let recompute = params
                .get("recompute")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let computed = ax.queries().communities_computed_at().await.ok().flatten();
            if recompute || computed.is_none() {
                ax.insights(1.0, 30, 30)
                    .await
                    .map_err(|e| format!("community detection failed: {e}"))?;
            }
            if let Err(e) = tracker::observe(ax.db_pool(), &tracker_key(ax)).await {
                tracing::debug!("node tracker snapshot failed: {e}");
            }
            let payload = get_graph(ax.db_pool(), limit_of(&params), &origin_of(&params))
                .await
                .map_err(|e| e.to_string())?;
            to_value(&payload)
        }
        "as_of" => {
            let at = params
                .get("at")
                .and_then(Value::as_i64)
                .ok_or("`at` must be a unix time in milliseconds")?;
            let ids: Vec<String> = sqlx::query_scalar(
                "SELECT DISTINCT node_key FROM graph_node_versions
                 WHERE valid_from <= ?
                   AND (valid_to IS NULL OR valid_to > ?)
                 ORDER BY node_key
                 LIMIT ?",
            )
            .bind(at)
            .bind(at)
            .bind(limit_of(&params))
            .fetch_all(ax.db_pool())
            .await
            .map_err(|e| e.to_string())?;
            let payload = get_graph_for_ids(ax.db_pool(), &ids)
                .await
                .map_err(|e| e.to_string())?;
            to_value(&payload)
        }
        "recent" => {
            let since = params
                .get("since")
                .and_then(Value::as_i64)
                .ok_or("`since` must be a unix time in milliseconds")?;
            let limit = params
                .get("limit")
                .and_then(Value::as_i64)
                .unwrap_or(RECENT_MAX)
                .clamp(1, RECENT_MAX) as usize;
            let key = tracker_key(ax);
            tracker::observe(ax.db_pool(), &key)
                .await
                .map_err(|e| e.to_string())?;
            let ids = tracker::created_since(&key, since, limit);
            let payload = get_graph_for_ids(ax.db_pool(), &ids)
                .await
                .map_err(|e| e.to_string())?;
            to_value(&payload)
        }
        "domain" => {
            // A saved overlay with flows (from an agent or a person) wins;
            // otherwise ax builds one from the index, so the view is never empty.
            let root = ax.project_root().to_path_buf();
            let saved = tokio::task::spawn_blocking(move || domain::load(&root))
                .await
                .map_err(|e| e.to_string())?;
            let note = match saved {
                Ok(graph) if graph.has_flows() => {
                    return serde_json::to_value(graph).map_err(|e| e.to_string());
                }
                Ok(_) => None,
                Err(e) => Some(format!(
                    ".ax/domain-graph.json was not used: {e}. This map is built from the index."
                )),
            };
            let mut graph = domain_auto::generate(ax.db_pool(), ax.project_root())
                .await
                .map_err(|e| format!("domain overlay: {e}"))?;
            graph.note = note;
            serde_json::to_value(graph).map_err(|e| e.to_string())
        }
        "export" => {
            let format = params
                .get("format")
                .and_then(Value::as_str)
                .unwrap_or("json");
            let fmt = export::GraphExportFormat::parse(format)?;
            let payload = get_graph(ax.db_pool(), limit_of(&params), &origin_of(&params))
                .await
                .map_err(|e| e.to_string())?;
            let project = ax
                .project_root()
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("project")
                .to_string();
            Ok(json!({
                "filename": fmt.filename(),
                "contentType": fmt.content_type(),
                "nodes": payload.nodes.len(),
                "edges": payload.edges.len(),
                "truncated": payload.truncated,
                "content": export::render(fmt, &project, &payload),
            }))
        }
        "node" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("`id` names the node")?;
            node_detail(ax, id).await
        }
        other => Err(format!(
            "unknown action '{other}' — use slice|as_of|recent|domain|export|node"
        )),
    }
}

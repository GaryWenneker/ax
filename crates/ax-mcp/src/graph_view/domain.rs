//! Read-only business-domain overlay (`.ax/domain-graph.json`), written anew
//! from `crates/ax-web/src/domain_graph.rs` (read only).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DOMAIN_GRAPH_FILE: &str = "domain-graph.json";
const MAX_NODES: usize = 2_000;
const MAX_EDGES: usize = 5_000;

const NODE_KINDS: &[&str] = &["domain", "flow", "step"];
const EDGE_KINDS: &[&str] = &[
    "contains_flow",
    "flow_step",
    "cross_domain",
    "owns",
    "contains",
    "integrates",
    "provides",
    "must_not_own",
    "must_not_duplicate",
    "must_not_fork",
    "emits",
    "consumed_by",
    "produces",
    "may_become",
    "creates",
    "may_be",
    "depends_on",
    "consumes",
    "accumulates",
    "limits",
    "defines",
    "references",
    "belongs_to",
    "proposes",
    "has",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DomainNode {
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code_node_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DomainEdge {
    pub source: String,
    pub target: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DomainGraph {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub nodes: Vec<DomainNode>,
    #[serde(default)]
    pub edges: Vec<DomainEdge>,
    /// True when ax built this overlay from the index (`domain_auto`), not a file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated: bool,
    /// Why the saved file was not used, shown under the map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn default_version() -> u32 {
    1
}

impl DomainGraph {
    pub fn empty() -> Self {
        Self {
            version: 1,
            nodes: Vec::new(),
            edges: Vec::new(),
            generated: false,
            note: None,
        }
    }

    /// A curated overlay: one with at least one flow. A file holding only the
    /// `ax init` responsibility seed (domains, no flows) is not one.
    pub fn has_flows(&self) -> bool {
        self.nodes.iter().any(|n| n.kind == "flow")
    }
}

pub fn domain_graph_path(project_root: &Path) -> PathBuf {
    project_root.join(".ax").join(DOMAIN_GRAPH_FILE)
}

pub fn validate(graph: &DomainGraph) -> Result<(), String> {
    if graph.nodes.len() > MAX_NODES {
        return Err(format!(
            "too many domain nodes ({}); max is {MAX_NODES}",
            graph.nodes.len()
        ));
    }
    if graph.edges.len() > MAX_EDGES {
        return Err(format!(
            "too many domain edges ({}); max is {MAX_EDGES}",
            graph.edges.len()
        ));
    }

    let mut ids = HashSet::with_capacity(graph.nodes.len());
    for node in &graph.nodes {
        if node.id.trim().is_empty() {
            return Err("domain node id must not be empty".into());
        }
        if node.name.trim().is_empty() {
            return Err(format!("domain node {} has an empty name", node.id));
        }
        if !NODE_KINDS.contains(&node.kind.as_str()) {
            return Err(format!(
                "unsupported domain node kind '{}' on {} (expected domain|flow|step)",
                node.kind, node.id
            ));
        }
        if !ids.insert(node.id.clone()) {
            return Err(format!("duplicate domain node id {}", node.id));
        }
    }

    for edge in &graph.edges {
        if !EDGE_KINDS.contains(&edge.kind.as_str()) {
            return Err(format!(
                "unsupported domain edge kind '{}' (expected a domain-flow kind or an architecture seed kind)",
                edge.kind
            ));
        }
        if !ids.contains(&edge.source) {
            return Err(format!("domain edge source {} is not a node", edge.source));
        }
        if !ids.contains(&edge.target) {
            return Err(format!("domain edge target {} is not a node", edge.target));
        }
        if edge.source == edge.target {
            return Err(format!(
                "domain edge {} → {} is a self-loop",
                edge.source, edge.target
            ));
        }
    }
    Ok(())
}

pub fn load(project_root: &Path) -> Result<DomainGraph, String> {
    let path = domain_graph_path(project_root);
    if !path.exists() {
        return Ok(DomainGraph::empty());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Ok(DomainGraph::empty());
    }
    let graph: DomainGraph =
        serde_json::from_slice(&bytes).map_err(|e| format!("parse {}: {e}", path.display()))?;
    validate(&graph)?;
    Ok(graph)
}

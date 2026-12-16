//! Scope-aware name matching with LRU cache.

use std::num::NonZeroUsize;

use lru::LruCache;

use ax_db::queries::QueryBuilder;
use ax_types::{EdgeKind, Node, NodeKind, ReferenceKind};

use crate::types::{ResolvedBy, ResolvedRef, UnresolvedRef};

pub struct NameMatcher {
    cache: LruCache<String, Vec<Node>>,
}

impl Default for NameMatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl NameMatcher {
    pub fn new() -> Self {
        Self {
            cache: LruCache::new(NonZeroUsize::new(1024).unwrap()),
        }
    }

    /// Forget every cached lookup. A resolver lives as long as its process (the
    /// MCP server, the watcher), while other runs delete and rename nodes; a
    /// name cached in an earlier run could point at a node that is gone, and its
    /// edge would then fail the foreign key (SQLite 787). Each run starts clean.
    pub fn clear(&mut self) {
        self.cache.clear();
    }

    /// The global name fallback. Only nodes whose kind fits the reference
    /// count; the same file wins, then the candidates whose directory shares
    /// the most leading segments with the referencing file. One survivor is
    /// an exact match. Several are a guess: the edge is marked ambiguous
    /// (`Fuzzy`, confidence `1 / n`), and above
    /// [`MAX_FUZZY_CANDIDATES`] the reference stays unresolved.
    pub async fn resolve_ref(
        &mut self,
        queries: &QueryBuilder,
        ref_: &UnresolvedRef,
    ) -> Option<ResolvedRef> {
        let nodes = self
            .cached_nodes_by_name(queries, &ref_.reference_name)
            .await;
        let mut candidates: Vec<Node> = nodes
            .into_iter()
            .filter(|n| kind_fits_reference(n.kind, ref_.reference_kind))
            .collect();
        if candidates.is_empty() {
            return None;
        }
        // Database order is not meaningful; keep the pick reproducible.
        candidates.sort_by(|a, b| {
            (a.file_path.as_str(), a.start_line, a.id.as_str()).cmp(&(
                b.file_path.as_str(),
                b.start_line,
                b.id.as_str(),
            ))
        });
        let nearest = nearest_candidates(candidates, &ref_.file_path);
        let target = nearest.first()?.clone();
        if nearest.len() == 1 {
            return self
                .commit_resolution(ref_, &target, ResolvedBy::ExactMatch)
                .await;
        }
        if nearest.len() > MAX_FUZZY_CANDIDATES {
            return None;
        }
        Some(ResolvedRef {
            original: ref_.clone(),
            target_node_id: target.id,
            confidence: 1.0 / nearest.len() as f64,
            resolved_by: ResolvedBy::Fuzzy,
        })
    }

    async fn cached_nodes_by_name(&mut self, queries: &QueryBuilder, name: &str) -> Vec<Node> {
        if let Some(hit) = self.cache.get(name) {
            return hit.clone();
        }
        let nodes = match queries.get_nodes_by_name(name).await {
            Ok(nodes) => nodes,
            Err(e) => {
                tracing::warn!("name lookup failed for {name:?}: {e}");
                return Vec::new();
            }
        };
        self.cache.put(name.to_string(), nodes.clone());
        nodes
    }

    pub async fn resolve_in_file(
        &mut self,
        queries: &QueryBuilder,
        ref_: &UnresolvedRef,
        file_path: &str,
    ) -> Option<ResolvedRef> {
        let nodes = queries
            .get_nodes_by_file(file_path)
            .await
            .unwrap_or_default();
        let callable: Vec<Node> = nodes
            .iter()
            .filter(|n| {
                n.name == ref_.reference_name
                    && matches!(
                        n.kind,
                        ax_types::NodeKind::Function | ax_types::NodeKind::Method
                    )
            })
            .cloned()
            .collect();
        if callable.is_empty() {
            return None;
        }
        self.commit_resolution(ref_, &callable[0], ResolvedBy::Import)
            .await
    }

    pub async fn match_function_ref(
        &mut self,
        queries: &QueryBuilder,
        ref_: &UnresolvedRef,
    ) -> Option<ResolvedRef> {
        if ref_.reference_kind != ReferenceKind::FunctionRef {
            return None;
        }
        let nodes = self
            .cached_nodes_by_name(queries, &ref_.reference_name)
            .await;
        let func_nodes: Vec<Node> = nodes
            .into_iter()
            .filter(|n| {
                matches!(
                    n.kind,
                    ax_types::NodeKind::Function | ax_types::NodeKind::Method
                )
            })
            .collect();
        if func_nodes.is_empty() {
            return None;
        }
        self.commit_resolution(ref_, &func_nodes[0], ResolvedBy::FunctionRef)
            .await
    }

    pub async fn resolve_deferred_call(
        &mut self,
        queries: &QueryBuilder,
        ref_: &UnresolvedRef,
    ) -> Option<ResolvedRef> {
        if ref_.reference_kind != ReferenceKind::Calls {
            return None;
        }
        if ref_.reference_name.starts_with("this.") {
            let method = ref_.reference_name.strip_prefix("this.").unwrap_or("");
            return self
                .resolve_method_in_file_scope(queries, ref_, method)
                .await;
        }
        if let Some(pos) = ref_.reference_name.find("().") {
            let inner = ref_.reference_name[..pos].trim();
            let method = ref_.reference_name[pos + 3..].trim();
            if !inner.is_empty() && !method.is_empty() {
                return self
                    .resolve_method_after_inner(queries, ref_, inner, method)
                    .await;
            }
        }
        None
    }

    async fn resolve_method_in_file_scope(
        &self,
        queries: &QueryBuilder,
        ref_: &UnresolvedRef,
        method: &str,
    ) -> Option<ResolvedRef> {
        let file_nodes = queries
            .get_nodes_by_file(&ref_.file_path)
            .await
            .unwrap_or_default();
        let class = file_nodes
            .iter()
            .filter(|n| n.kind == ax_types::NodeKind::Class)
            .filter(|n| ref_.line >= n.start_line && ref_.line <= n.end_line)
            .max_by_key(|n| n.start_line);
        let method_node = file_nodes.iter().find(|n| {
            n.kind == ax_types::NodeKind::Method
                && n.name == method
                && class.is_none_or(|c| n.start_line >= c.start_line && n.end_line <= c.end_line)
        });
        if let Some(target) = method_node {
            return self
                .commit_resolution(ref_, target, ResolvedBy::ExactMatch)
                .await;
        }
        None
    }

    async fn resolve_method_after_inner(
        &self,
        queries: &QueryBuilder,
        ref_: &UnresolvedRef,
        inner: &str,
        method: &str,
    ) -> Option<ResolvedRef> {
        let inner_name = inner.split('.').next().unwrap_or(inner).trim();
        if inner_name.is_empty() {
            return None;
        }
        let file_nodes = queries
            .get_nodes_by_file(&ref_.file_path)
            .await
            .unwrap_or_default();
        let inner_node = file_nodes.iter().find(|n| {
            matches!(
                n.kind,
                ax_types::NodeKind::Function
                    | ax_types::NodeKind::Method
                    | ax_types::NodeKind::Class
            ) && n.name == inner_name
        });
        if let Some(inner_node) = inner_node {
            let class = if inner_node.kind == ax_types::NodeKind::Class {
                Some(inner_node)
            } else {
                file_nodes
                    .iter()
                    .filter(|n| n.kind == ax_types::NodeKind::Class)
                    .filter(|n| {
                        inner_node.start_line >= n.start_line && inner_node.end_line <= n.end_line
                    })
                    .max_by_key(|n| n.start_line)
            };
            if let Some(class) = class {
                let method_node = file_nodes.iter().find(|n| {
                    n.kind == ax_types::NodeKind::Method
                        && n.name == method
                        && n.start_line >= class.start_line
                        && n.end_line <= class.end_line
                });
                if let Some(target) = method_node {
                    return self
                        .commit_resolution(ref_, target, ResolvedBy::ExactMatch)
                        .await;
                }
            }
        }
        None
    }

    /// Build the resolution. The edge is written later in one batch by
    /// `ReferenceResolver::resolve_all` (see `resolved_edge`).
    async fn commit_resolution(
        &self,
        ref_: &UnresolvedRef,
        target: &Node,
        resolved_by: ResolvedBy,
    ) -> Option<ResolvedRef> {
        Some(ResolvedRef {
            original: ref_.clone(),
            target_node_id: target.id.clone(),
            confidence: 1.0,
            resolved_by,
        })
    }
}

/// Above this many equally near candidates a name match is a coin toss, so
/// the reference is left unresolved instead of guessed.
pub const MAX_FUZZY_CANDIDATES: usize = 8;

/// Whether a node of `kind` can be the target of a reference of `reference`.
fn kind_fits_reference(kind: NodeKind, reference: ReferenceKind) -> bool {
    use NodeKind as K;
    let type_like = matches!(
        kind,
        K::Class | K::Struct | K::Interface | K::Trait | K::Protocol
    );
    match reference {
        // A call may go through a variable that holds a closure.
        ReferenceKind::Calls | ReferenceKind::FunctionRef => matches!(
            kind,
            K::Function
                | K::Method
                | K::Class
                | K::Struct
                | K::Component
                | K::Variable
                | K::Constant
        ),
        ReferenceKind::Instantiates => matches!(kind, K::Class | K::Struct | K::Component),
        ReferenceKind::Extends | ReferenceKind::Implements => type_like,
        ReferenceKind::TypeOf | ReferenceKind::Returns => {
            type_like || matches!(kind, K::Enum | K::TypeAlias)
        }
        ReferenceKind::Decorates | ReferenceKind::Overrides => {
            matches!(kind, K::Function | K::Method | K::Class)
        }
        ReferenceKind::Imports
        | ReferenceKind::References
        | ReferenceKind::Contains
        | ReferenceKind::Exports => !matches!(
            kind,
            K::File | K::Doc | K::Route | K::Import | K::Export | K::Parameter | K::Table
        ),
    }
}

/// The candidates closest to `from_file`: the ones in that file, else the
/// ones whose directory shares the most leading segments with it.
fn nearest_candidates(candidates: Vec<Node>, from_file: &str) -> Vec<Node> {
    if from_file.is_empty() {
        return candidates;
    }
    let same_file: Vec<Node> = candidates
        .iter()
        .filter(|n| n.file_path == from_file)
        .cloned()
        .collect();
    if !same_file.is_empty() {
        return same_file;
    }
    let from_dirs = dir_segments(from_file);
    let shared = |n: &Node| {
        dir_segments(&n.file_path)
            .iter()
            .zip(&from_dirs)
            .take_while(|(a, b)| a == b)
            .count()
    };
    let best = candidates.iter().map(shared).max().unwrap_or(0);
    if best == 0 {
        return candidates;
    }
    candidates
        .into_iter()
        .filter(|n| shared(n) == best)
        .collect()
}

fn dir_segments(path: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    parts.pop();
    parts
}

pub(crate) fn reference_kind_to_edge(kind: ReferenceKind) -> EdgeKind {
    match kind {
        ReferenceKind::Calls => EdgeKind::Calls,
        ReferenceKind::Imports => EdgeKind::Imports,
        ReferenceKind::References | ReferenceKind::FunctionRef => EdgeKind::References,
        ReferenceKind::TypeOf => EdgeKind::TypeOf,
        ReferenceKind::Returns => EdgeKind::Returns,
        ReferenceKind::Extends => EdgeKind::Extends,
        ReferenceKind::Implements => EdgeKind::Implements,
        ReferenceKind::Contains => EdgeKind::Contains,
        ReferenceKind::Exports => EdgeKind::Exports,
        ReferenceKind::Instantiates => EdgeKind::Instantiates,
        ReferenceKind::Overrides => EdgeKind::Overrides,
        ReferenceKind::Decorates => EdgeKind::Decorates,
    }
}

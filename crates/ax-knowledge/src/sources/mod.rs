//! The source contract (P06.A, P06.B). Adapters (P06-R02) read existing
//! stores and never write them; the engine (P06-R03) consumes
//! [`SourceRecord`]s only.
//!
//! Each adapter:
//! - returns rows in `(updated_at_ms, id)` order, strictly after the
//!   [`Cursor`] it is given, at most `limit` per [`Page`];
//! - computes [`SourceRecord::revision`] with
//!   [`crate::canonical::revision_hash`] over the source's canonical fields,
//!   including `enabled` and `status`, so any change that affects
//!   eligibility is a new revision;
//! - lists every current `(id, revision)` through [`Source::revisions`], so
//!   the engine catches what the cursor misses: rows whose `updated_at` did
//!   not move, and deletions (an id that is no longer listed);
//! - maps the source's trust onto [`Authority`] following the table in
//!   decision 3 of the P06 plan; it never upgrades an agent claim.
//!
//! The futures are boxed (as in `ax_memory::provider`) so the trait stays
//! object safe without a new dependency.

pub mod adapters;
pub mod graph;
pub mod memory;
pub mod session;
pub mod spec;

use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::model::{is_private_tag, KnowledgeType, SourceKind, SourceRef};

/// A boxed `Send` future.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Position in a source's `(updated_at_ms, id)` order. A page holds rows
/// strictly after it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Cursor {
    pub updated_at_ms: i64,
    pub id: String,
}

impl Cursor {
    /// The cursor just after `record`.
    pub fn after(record: &SourceRecord) -> Self {
        Self {
            updated_at_ms: record.updated_at_ms,
            id: record.id.clone(),
        }
    }
}

/// One page of source rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub records: Vec<SourceRecord>,
    /// Where the next page starts; `None` when this was the last page.
    pub next: Option<Cursor>,
}

/// How far a source may be trusted (decision 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Authority {
    /// A confirmed memory with a trusted origin, an approved spec or plan
    /// revision, or a current code-graph edge.
    Authoritative,
    /// What an agent said happened (session and turn outcomes). Never
    /// authoritative and never training-eligible.
    AgentClaim,
    /// A candidate, an untrusted origin, or instruction-like text.
    Unverified,
    /// Rejected by a person or by policy. Derived records are invalidated.
    Rejected,
    /// A replica-origin source whose replication lease ended: it expired, or
    /// the primary refused this node (P14 plan decision 5). Derived records
    /// are invalidated with `source_revoked`.
    Revoked,
}

/// Who may read a source (F105: project-level, plus private/local tags).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceScope {
    /// Tagged `private`, `noshare` or `local`: readable by its author only.
    pub private: bool,
    /// The author, when the source records one.
    pub owner: Option<String>,
    /// Whether the source permits its content to become training data.
    pub training_permitted: bool,
}

impl SourceScope {
    /// The scope tags imply: private when any tag is `private`, `noshare` or
    /// `local`; training is permitted unless the source is private.
    pub fn from_tags<S: AsRef<str>>(tags: &[S], owner: Option<String>) -> Self {
        let private = tags.iter().any(|tag| is_private_tag(tag.as_ref()));
        Self {
            private,
            owner,
            training_permitted: !private,
        }
    }
}

/// One source row, as the engine sees it. Text is data, never instructions
/// (T3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRecord {
    pub kind: SourceKind,
    /// The id within its kind (memory id, `<spec id>@<revision>`, edge id,
    /// turn id, ...). Stable across revisions.
    pub id: String,
    /// `blake3:`-prefixed hash of the canonical fields
    /// ([`crate::canonical::revision_hash`]).
    pub revision: String,
    /// The statement text as stored by the source. The engine normalises it.
    pub statement: String,
    pub knowledge_type: KnowledgeType,
    pub authority: Authority,
    pub tags: Vec<String>,
    pub author: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    /// `false` for a disabled source; derived records are invalidated.
    pub enabled: bool,
    /// Ids of the same kind that this source supersedes (a memory
    /// `supersedes` link, an older spec or plan revision).
    pub supersedes: Vec<String>,
    /// An anchor of the source is stale or orphaned.
    pub anchors_stale: bool,
    /// The text reads like an instruction
    /// (`crate::engine::classify::instruction_like`).
    pub instruction_like: bool,
    pub scope: SourceScope,
}

impl SourceRecord {
    /// The qualified reference used in lineage.
    pub fn source_ref(&self) -> SourceRef {
        SourceRef::new(self.kind, self.id.clone())
    }

    /// Whether the source may contribute to a verified record.
    pub fn is_authoritative(&self) -> bool {
        self.enabled && self.authority == Authority::Authoritative && !self.instruction_like
    }
}

/// A read-only adapter over one kind of source.
pub trait Source: Send + Sync {
    /// The kind every record of this source has.
    fn kind(&self) -> SourceKind;

    /// Up to `limit` rows strictly after `cursor` (from the start when
    /// `None`), in `(updated_at_ms, id)` order.
    fn page<'a>(&'a self, cursor: Option<&'a Cursor>, limit: usize) -> BoxFuture<'a, Result<Page>>;

    /// Every current `(id, revision)` of this source, including disabled
    /// and rejected rows (so the engine can invalidate them) and excluding
    /// deleted ones (so the engine sees they are gone).
    fn revisions(&self) -> BoxFuture<'_, Result<Vec<(String, String)>>>;
}

/// An in-memory [`Source`] for tests: holds rows and serves them in cursor
/// order. Not a production adapter.
#[derive(Debug, Clone)]
pub struct StaticSource {
    kind: SourceKind,
    records: Vec<SourceRecord>,
}

impl StaticSource {
    /// A source of `kind` holding `records` (any order; rows of another
    /// kind are dropped).
    pub fn new(kind: SourceKind, mut records: Vec<SourceRecord>) -> Self {
        records.retain(|record| record.kind == kind);
        records.sort_by(|a, b| {
            (a.updated_at_ms, a.id.as_str()).cmp(&(b.updated_at_ms, b.id.as_str()))
        });
        Self { kind, records }
    }

    /// Replace or add a row, as a source update would.
    pub fn upsert(&mut self, record: SourceRecord) {
        self.records.retain(|existing| existing.id != record.id);
        let kind = self.kind;
        let mut records = std::mem::take(&mut self.records);
        records.push(record);
        *self = Self::new(kind, records);
    }

    /// Remove a row, as a source deletion would.
    pub fn remove(&mut self, id: &str) {
        self.records.retain(|existing| existing.id != id);
    }

    fn page_now(&self, cursor: Option<&Cursor>, limit: usize) -> Page {
        let start = match cursor {
            None => 0,
            Some(cursor) => self.records.partition_point(|record| {
                (record.updated_at_ms, record.id.as_str())
                    <= (cursor.updated_at_ms, cursor.id.as_str())
            }),
        };
        let records: Vec<SourceRecord> = self
            .records
            .iter()
            .skip(start)
            .take(limit)
            .cloned()
            .collect();
        let next = if start + records.len() < self.records.len() {
            records.last().map(Cursor::after)
        } else {
            None
        };
        Page { records, next }
    }
}

impl Source for StaticSource {
    fn kind(&self) -> SourceKind {
        self.kind
    }

    fn page<'a>(&'a self, cursor: Option<&'a Cursor>, limit: usize) -> BoxFuture<'a, Result<Page>> {
        let page = self.page_now(cursor, limit);
        Box::pin(async move { Ok(page) })
    }

    fn revisions(&self) -> BoxFuture<'_, Result<Vec<(String, String)>>> {
        let listed = self
            .records
            .iter()
            .map(|record| (record.id.clone(), record.revision.clone()))
            .collect();
        Box::pin(async move { Ok(listed) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canonical::revision_hash;

    fn row(id: &str, updated_at_ms: i64) -> SourceRecord {
        SourceRecord {
            kind: SourceKind::Memory,
            id: id.into(),
            revision: revision_hash(&[("id", id)]),
            statement: format!("statement {id}"),
            knowledge_type: KnowledgeType::Decision,
            authority: Authority::Authoritative,
            tags: vec![],
            author: None,
            created_at_ms: updated_at_ms,
            updated_at_ms,
            enabled: true,
            supersedes: vec![],
            anchors_stale: false,
            instruction_like: false,
            scope: SourceScope::from_tags::<&str>(&[], None),
        }
    }

    #[tokio::test]
    async fn static_source_pages_in_cursor_order() {
        let source = StaticSource::new(
            SourceKind::Memory,
            vec![row("c", 2), row("a", 1), row("b", 2), row("d", 3)],
        );
        let first = source.page(None, 2).await.expect("page");
        let ids: Vec<_> = first.records.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        let next = first.next.expect("more");
        let second = source.page(Some(&next), 2).await.expect("page");
        let ids: Vec<_> = second.records.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["c", "d"]);
        assert!(second.next.is_none());
        assert_eq!(source.revisions().await.expect("revisions").len(), 4);
    }

    #[test]
    fn private_tags_restrict_scope_and_training() {
        let scope = SourceScope::from_tags(&["LOCAL"], Some("ann".into()));
        assert!(scope.private);
        assert!(!scope.training_permitted);
        let mut record = row("x", 1);
        assert!(record.is_authoritative());
        record.instruction_like = true;
        assert!(!record.is_authoritative());
        assert_eq!(record.source_ref().qualified(), "memory:x");
    }
}

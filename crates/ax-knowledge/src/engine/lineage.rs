//! The engine's view of the lineage table during a run.
//!
//! The store's lineage reads ([`KnowledgeStore::records_for_source`],
//! [`KnowledgeStore::lineage_by_kind`]) see committed rows only. A run
//! writes inside an open [`crate::store::Batch`] (in a dry run, one batch
//! that is never committed), so the view lays the run's own lineage changes
//! over the committed rows. In a real run the overlay agrees with what is
//! committed after each batch, so applying it again is harmless.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::Result;
use crate::model::{SourceKind, SourceRef};
use crate::store::KnowledgeStore;

/// Per source id of one kind: the records holding it, with the revision
/// each holds.
pub type KindLineage = BTreeMap<String, BTreeMap<String, String>>;

/// Committed lineage plus this run's changes.
#[derive(Debug, Clone, Default)]
pub struct LineageView {
    /// Per source: knowledge id → `Some(revision)` (held) or `None`
    /// (removed) by this run.
    changes: BTreeMap<SourceRef, BTreeMap<String, Option<String>>>,
}

impl LineageView {
    /// This run made `knowledge_id` hold `source` at `revision`.
    pub fn record_added(&mut self, source: &SourceRef, knowledge_id: &str, revision: &str) {
        self.changes
            .entry(source.clone())
            .or_default()
            .insert(knowledge_id.to_string(), Some(revision.to_string()));
    }

    /// This run removed `source` from `knowledge_id`.
    pub fn record_removed(&mut self, source: &SourceRef, knowledge_id: &str) {
        self.changes
            .entry(source.clone())
            .or_default()
            .insert(knowledge_id.to_string(), None);
    }

    /// Ids of the records whose lineage holds `source`, in id order.
    pub async fn records_for(
        &self,
        store: &KnowledgeStore,
        source: &SourceRef,
    ) -> Result<Vec<String>> {
        let mut ids: BTreeSet<String> = store
            .records_for_source(source)
            .await?
            .into_iter()
            .collect();
        if let Some(changes) = self.changes.get(source) {
            for (id, state) in changes {
                if state.is_some() {
                    ids.insert(id.clone());
                } else {
                    ids.remove(id);
                }
            }
        }
        Ok(ids.into_iter().collect())
    }

    /// Every source id of `kind` that some record holds, with its holders.
    pub async fn by_kind(&self, store: &KnowledgeStore, kind: SourceKind) -> Result<KindLineage> {
        let mut out: KindLineage = BTreeMap::new();
        for entry in store.lineage_by_kind(kind).await? {
            out.entry(entry.source.id)
                .or_default()
                .insert(entry.knowledge_id, entry.source_revision);
        }
        for (source, changes) in self
            .changes
            .iter()
            .filter(|(source, _)| source.kind == kind)
        {
            for (id, state) in changes {
                match state {
                    Some(revision) => {
                        out.entry(source.id.clone())
                            .or_default()
                            .insert(id.clone(), revision.clone());
                    }
                    None => {
                        if let Some(holders) = out.get_mut(&source.id) {
                            holders.remove(id);
                        }
                    }
                }
            }
        }
        out.retain(|_, holders| !holders.is_empty());
        Ok(out)
    }
}

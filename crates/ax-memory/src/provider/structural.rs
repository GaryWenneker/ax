//! Structural provider: personalized PageRank over memory anchors.

use sqlx::SqlitePool;

use super::{
    available_result, check_query, Availability, BoxFuture, Evidence, EvidenceSource,
    MemoryProvider, ProviderError, ProviderInfo, ProviderItem, ProviderKind, ProviderQuery,
    ProviderResult, RecallScope, PROVIDER_VERSION,
};

/// Ranks hot memories by the anchor PageRank hot recall uses as a boost
/// (`store::anchor_pagerank`), seeded by the memories that name
/// [`ProviderQuery::files`]. The query text is not used: without files there
/// are no seeds and the result is empty. Archive queries are unsupported,
/// because recall never ranks the archive this way.
#[derive(Debug, Clone, Copy, Default)]
pub struct StructuralProvider {
    scope: RecallScope,
}

impl StructuralProvider {
    pub fn new(scope: RecallScope) -> Self {
        Self { scope }
    }

    async fn run(
        &self,
        pool: &SqlitePool,
        query: &ProviderQuery,
    ) -> Result<ProviderResult, ProviderError> {
        let start = std::time::Instant::now();
        check_query(query)?;
        if query.freshness.include_archive {
            return Err(ProviderError::Unsupported {
                reason: "structural ranking covers hot memories only".into(),
            });
        }
        let ranks = crate::store::anchor_pagerank(pool, &query.files).await;
        let mut scored: Vec<(String, f64)> = ranks
            .into_iter()
            .filter(|(_, score)| score.is_finite() && *score > 0.0)
            .collect();
        let ids: Vec<String> = scored.iter().map(|(id, _)| id.clone()).collect();
        let set = self.scope.hot_set(query.purpose);
        let hot = crate::store::hot_ids_among(pool, &ids, set).await?;
        scored.retain(|(id, _)| hot.contains(id));
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scored.truncate(query.limit);
        let seeds: Vec<Evidence> = query
            .files
            .iter()
            .take(8)
            .map(|path| Evidence::file(path.clone()))
            .collect();
        let items = scored
            .into_iter()
            .enumerate()
            .map(|(rank, (id, score))| {
                let mut evidence = vec![
                    Evidence::memory_row(id.clone()),
                    Evidence {
                        source: EvidenceSource::Anchor,
                        reference: "memory_anchors".into(),
                    },
                ];
                evidence.extend(seeds.iter().cloned());
                ProviderItem {
                    memory_id: id,
                    score,
                    rank,
                    evidence,
                }
            })
            .collect();
        Ok(available_result(self.info(), items, start))
    }
}

impl MemoryProvider for StructuralProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "structural".into(),
            kind: ProviderKind::Structural,
            version: PROVIDER_VERSION.into(),
            model_version: None,
            external: false,
        }
    }

    fn availability(&self) -> Availability {
        Availability::Available
    }

    fn retrieve<'a>(
        &'a self,
        pool: &'a SqlitePool,
        query: &'a ProviderQuery,
    ) -> BoxFuture<'a, Result<ProviderResult, ProviderError>> {
        Box::pin(self.run(pool, query))
    }
}

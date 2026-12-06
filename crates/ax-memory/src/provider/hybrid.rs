//! Hybrid provider: today's recall, unchanged.

use sqlx::SqlitePool;

use super::{
    available_result, check_query, Availability, BoxFuture, Evidence, MemoryProvider,
    ProviderError, ProviderInfo, ProviderItem, ProviderKind, ProviderQuery, ProviderResult,
    RecallScope, PROVIDER_VERSION,
};

/// Calls `store::recall_scoped` with the query's text, limit (at least 1, as
/// `ax_memory::search` clamps it), files and
/// archive flag, so its ids, order and scores are exactly those of free-text
/// recall: [`RecallScope::Injectable`] matches `ax_memory::search` at hot depth
/// (and at archive depth before its archive spread), [`RecallScope::All`]
/// matches `ax_memory::recall`. Preflight's extra filtering (cues, injectable
/// status, overfetch) stays in `recall_for_prompt_near` and is not repeated here.
#[derive(Debug, Clone, Copy, Default)]
pub struct HybridProvider {
    scope: RecallScope,
}

impl HybridProvider {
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
        let include_recall_only =
            matches!(self.scope.hot_set(query.purpose), crate::store::HotSet::All);
        // Clamped exactly like `ax_memory::search`, so a limit of 0 answers
        // what free-text recall answers (one result at most).
        let limit = query.limit.max(1);
        let matches = crate::store::recall_scoped(
            pool,
            &query.text,
            limit,
            &query.files,
            query.freshness.include_archive,
            include_recall_only,
        )
        .await?;
        let items = matches
            .into_iter()
            .enumerate()
            .map(|(rank, hit)| {
                let mut evidence = vec![Evidence::memory_row(hit.memory.id.clone())];
                if crate::brain::files_overlap(&query.files, &hit.memory.files) {
                    evidence.extend(hit.memory.files.iter().cloned().map(Evidence::file));
                }
                ProviderItem {
                    memory_id: hit.memory.id,
                    score: hit.score,
                    rank,
                    evidence,
                }
            })
            .collect();
        Ok(available_result(self.info(), items, start))
    }
}

impl MemoryProvider for HybridProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "hybrid".into(),
            kind: ProviderKind::Hybrid,
            version: PROVIDER_VERSION.into(),
            model_version: Some(crate::embed::ACTIVE_MODEL.into()),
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

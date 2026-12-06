//! Lexical provider: the FTS5 bm25 ranking recall already runs.

use sqlx::SqlitePool;

use super::{
    available_result, check_query, ranked_items, Availability, BoxFuture, MemoryProvider,
    ProviderError, ProviderInfo, ProviderKind, ProviderQuery, ProviderResult, RecallScope,
    PROVIDER_VERSION,
};

/// Full-text ranking only (`store::fts_ranking`), without PMI expansion,
/// vector fusion, decay or the coverage floor that hybrid recall adds.
#[derive(Debug, Clone, Copy, Default)]
pub struct LexicalProvider {
    scope: RecallScope,
}

impl LexicalProvider {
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
        let set = self.scope.hot_set(query.purpose);
        let ids = crate::store::fts_ranking(
            pool,
            &query.text,
            query.limit,
            query.freshness.include_archive,
            set,
        )
        .await?;
        Ok(available_result(
            self.info(),
            ranked_items(ids, query.limit),
            start,
        ))
    }
}

impl MemoryProvider for LexicalProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "lexical".into(),
            kind: ProviderKind::Lexical,
            version: PROVIDER_VERSION.into(),
            model_version: None,
            external: false,
        }
    }

    fn availability(&self) -> Availability {
        // FTS5 is part of the memory schema; there is nothing optional to miss.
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

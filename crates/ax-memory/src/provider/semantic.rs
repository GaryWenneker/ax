//! Semantic provider: the local hashed-embedding ranking recall already runs.

use sqlx::SqlitePool;

use super::{
    available_result, check_query, ranked_items, Availability, BoxFuture, MemoryProvider,
    ProviderError, ProviderInfo, ProviderKind, ProviderQuery, ProviderResult, RecallScope,
    PROVIDER_VERSION,
};

/// Vector ranking only (`store::vector_ranking`). Hot recall scores the
/// `memories.embedding` column by cosine and needs no extension. Archive
/// recall runs sqlite-vec KNN over `memory_vec`, which needs the vec0 module
/// loaded into the connection (`ax_db::Database::open` registers it).
#[derive(Debug, Clone, Copy, Default)]
pub struct SemanticProvider {
    scope: RecallScope,
}

impl SemanticProvider {
    pub fn new(scope: RecallScope) -> Self {
        Self { scope }
    }

    /// Archive availability for this pool: `Unavailable` when the sqlite-vec
    /// module is not loaded, which only archive queries need. Read-only.
    pub async fn probe_archive(pool: &SqlitePool) -> Availability {
        match sqlx::query_scalar::<_, String>("SELECT vec_version()")
            .fetch_one(pool)
            .await
        {
            Ok(_) => Availability::Available,
            Err(error) => Availability::Unavailable {
                reason: format!("sqlite-vec is not loaded: {error}"),
            },
        }
    }

    async fn run(
        &self,
        pool: &SqlitePool,
        query: &ProviderQuery,
    ) -> Result<ProviderResult, ProviderError> {
        let start = std::time::Instant::now();
        check_query(query)?;
        let archive = query.freshness.include_archive;
        if archive {
            if let Availability::Unavailable { reason } = Self::probe_archive(pool).await {
                return Err(ProviderError::Unavailable { reason });
            }
        }
        let set = self.scope.hot_set(query.purpose);
        let ids =
            crate::store::vector_ranking(pool, &query.text, query.limit, archive, set).await?;
        Ok(available_result(
            self.info(),
            ranked_items(ids, query.limit),
            start,
        ))
    }
}

impl MemoryProvider for SemanticProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "semantic".into(),
            kind: ProviderKind::Semantic,
            version: PROVIDER_VERSION.into(),
            model_version: Some(crate::embed::ACTIVE_MODEL.into()),
            external: false,
        }
    }

    fn availability(&self) -> Availability {
        // The embedder is built in and hot rows carry their own vectors. The
        // archive's extension is checked per pool, at retrieval.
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

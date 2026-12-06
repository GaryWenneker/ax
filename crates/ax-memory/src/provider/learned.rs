//! Learned provider: not implemented. Learned memory is advisory only.

use sqlx::SqlitePool;

use super::{
    Availability, BoxFuture, MemoryProvider, ProviderError, ProviderInfo, ProviderKind,
    ProviderQuery, ProviderResult, PROVIDER_VERSION,
};

/// Placeholder for learned memory. It reports
/// [`Availability::Unimplemented`] and refuses every query, so it never
/// returns items or claims. Once implemented it may return
/// [`super::ClaimStatus::Hypothesis`] claims only, and nothing may require it.
#[derive(Debug, Clone, Copy, Default)]
pub struct LearnedProvider;

impl LearnedProvider {
    pub fn new() -> Self {
        Self
    }
}

impl MemoryProvider for LearnedProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "learned".into(),
            kind: ProviderKind::Learned,
            version: PROVIDER_VERSION.into(),
            model_version: None,
            external: false,
        }
    }

    fn availability(&self) -> Availability {
        Availability::Unimplemented
    }

    fn retrieve<'a>(
        &'a self,
        _pool: &'a SqlitePool,
        _query: &'a ProviderQuery,
    ) -> BoxFuture<'a, Result<ProviderResult, ProviderError>> {
        let refused: Result<ProviderResult, ProviderError> = Err(ProviderError::Unsupported {
            reason: "learned memory is not implemented".into(),
        });
        Box::pin(std::future::ready(refused))
    }
}

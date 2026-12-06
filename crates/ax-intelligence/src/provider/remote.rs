//! A provider reached over HTTP: one dialect, one pinned endpoint, one
//! credential reference that is resolved for each call.

use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;

use crate::contract::{
    IntelligenceRequest, IntelligenceResponse, ModelCapabilities, ModelDescriptor,
    ProviderCapabilities,
};
use crate::credentials::Secret;
use crate::endpoint::Pinned;
use crate::error::IntelligenceError;
use crate::provider::dialect::{self, Dialect};
use crate::provider::http::Transport;
use crate::provider::{IntelligenceProvider, ProviderHealth};

/// Gives the credential for one call. `Ok(None)` for a provider without one.
pub type KeySource = Arc<dyn Fn() -> Result<Option<Secret>, IntelligenceError> + Send + Sync>;

pub struct RemoteProvider {
    pub id: String,
    pub dialect: Dialect,
    pub pinned: Pinned,
    pub local: bool,
    pub transport: Arc<dyn Transport>,
    pub key: KeySource,
    /// Capability records from configuration. They add to, and win over, what
    /// the provider lists.
    pub overrides: Vec<ModelDescriptor>,
    pub max_response_bytes: u64,
}

impl RemoteProvider {
    fn capabilities_of(&self, model: &str) -> ModelCapabilities {
        self.overrides
            .iter()
            .find(|descriptor| descriptor.model_id == model)
            .map(|descriptor| descriptor.capabilities.clone())
            .unwrap_or_default()
    }
}

#[async_trait]
impl IntelligenceProvider for RemoteProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            model_discovery: true,
            embeddings: false,
            local: self.local,
            streaming: false,
        }
    }

    /// One model listing: the cheapest call that proves the endpoint answers
    /// and the credential is accepted.
    async fn health(&self) -> Result<ProviderHealth, IntelligenceError> {
        let started = Instant::now();
        let outcome = self.models().await;
        Ok(ProviderHealth {
            provider_id: self.id.clone(),
            reachable: outcome.is_ok(),
            latency_ms: started.elapsed().as_millis() as u64,
            error_code: outcome.err().map(|error| error.code().to_string()),
        })
    }

    async fn models(&self) -> Result<Vec<ModelDescriptor>, IntelligenceError> {
        let key = (self.key)()?;
        let request = dialect::models_request(self.dialect, key.as_ref(), 15_000);
        let response = self
            .transport
            .send(request, &self.pinned, self.max_response_bytes)
            .await?;
        let mut models = dialect::parse_models(self.dialect, &self.id, &response)?;
        for descriptor in &self.overrides {
            models.retain(|model| model.model_id != descriptor.model_id);
            let mut descriptor = descriptor.clone();
            descriptor.provider_id = self.id.clone();
            descriptor.source = "override".into();
            models.push(descriptor);
        }
        models.sort_by(|a, b| a.model_id.cmp(&b.model_id));
        Ok(models)
    }

    async fn execute(
        &self,
        request: IntelligenceRequest,
    ) -> Result<IntelligenceResponse, IntelligenceError> {
        if request.model.is_empty() {
            return Err(IntelligenceError::ModelNotFound);
        }
        let key = (self.key)()?;
        let outbound = dialect::generate_request(
            self.dialect,
            &request,
            &self.capabilities_of(&request.model),
            key.as_ref(),
        );
        let response = self
            .transport
            .send(outbound, &self.pinned, self.max_response_bytes)
            .await?;
        let mut parsed = dialect::parse_generate(self.dialect, &request, &response)?;
        parsed.execution.provider = self.id.clone();
        Ok(parsed)
    }
}

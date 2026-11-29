//! The one interface every model sits behind.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::contract::{
    IntelligenceRequest, IntelligenceResponse, ModelDescriptor, ProviderCapabilities,
};
use crate::error::IntelligenceError;

pub mod dialect;
pub mod http;
pub mod mock;
pub mod remote;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHealth {
    pub provider_id: String,
    pub reachable: bool,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

#[async_trait]
pub trait IntelligenceProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    fn capabilities(&self) -> ProviderCapabilities;
    async fn health(&self) -> Result<ProviderHealth, IntelligenceError>;
    async fn models(&self) -> Result<Vec<ModelDescriptor>, IntelligenceError>;
    async fn execute(
        &self,
        request: IntelligenceRequest,
    ) -> Result<IntelligenceResponse, IntelligenceError>;
}

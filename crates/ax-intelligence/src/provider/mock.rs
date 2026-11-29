//! A provider with fixed answers. It opens no socket and reads no clock for
//! its output, so the same request gives the same response on every run.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use crate::contract::{
    Execution, IntelligenceRequest, IntelligenceResponse, ModelCapabilities, ModelDescriptor,
    ProviderCapabilities, ResponseStatus, TaskKind, Usage, CONTRACT_VERSION,
};
use crate::error::IntelligenceError;
use crate::provider::{IntelligenceProvider, ProviderHealth};

pub const MOCK_PROVIDER_ID: &str = "mock";
pub const MOCK_MODEL_ID: &str = "mock-1";

#[derive(Debug, Default)]
pub struct MockProvider {
    id: Option<String>,
    fail_first: u64,
    fixtures: BTreeMap<TaskKind, Value>,
    delay: Option<Duration>,
    failure: Option<IntelligenceError>,
    calls: AtomicU64,
}

impl MockProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// A mock that answers under another provider id.
    pub fn named(id: &str) -> Self {
        Self {
            id: Some(id.to_string()),
            ..Self::default()
        }
    }

    /// Fail the first `calls` calls with the injected failure, then answer.
    pub fn fail_first(mut self, calls: u64, error: IntelligenceError) -> Self {
        self.fail_first = calls;
        self.failure = Some(error);
        self
    }

    /// The structured output returned for every request of `task`.
    pub fn with_fixture(mut self, task: TaskKind, output: Value) -> Self {
        self.fixtures.insert(task, output);
        self
    }

    pub fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }

    pub fn failing(mut self, error: IntelligenceError) -> Self {
        self.failure = Some(error);
        self
    }

    /// How many times `execute` was entered.
    pub fn calls(&self) -> u64 {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl IntelligenceProvider for MockProvider {
    fn provider_id(&self) -> &str {
        self.id.as_deref().unwrap_or(MOCK_PROVIDER_ID)
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            model_discovery: true,
            embeddings: false,
            local: true,
            streaming: false,
        }
    }

    async fn health(&self) -> Result<ProviderHealth, IntelligenceError> {
        Ok(ProviderHealth {
            provider_id: MOCK_PROVIDER_ID.into(),
            reachable: true,
            latency_ms: 0,
            error_code: None,
        })
    }

    async fn models(&self) -> Result<Vec<ModelDescriptor>, IntelligenceError> {
        Ok(vec![ModelDescriptor {
            provider_id: MOCK_PROVIDER_ID.into(),
            model_id: MOCK_MODEL_ID.into(),
            model_version: "1".into(),
            capabilities: ModelCapabilities {
                context_window: Some(1_000_000),
                max_output_tokens: Some(100_000),
                structured_output: Some(true),
                json_schema: Some(true),
                reasoning: Some(false),
                embeddings: Some(false),
                streaming: Some(false),
                batch: Some(false),
                prompt_caching: Some(false),
                input_price: Some(0.0),
                output_price: Some(0.0),
                reasoning_price: Some(0.0),
                price_currency: "USD".into(),
                ..ModelCapabilities::default()
            },
            source: "preset".into(),
        }])
    }

    async fn execute(
        &self,
        request: IntelligenceRequest,
    ) -> Result<IntelligenceResponse, IntelligenceError> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(delay) = self.delay {
            tokio::time::sleep(delay).await;
        }
        if let Some(failure) = &self.failure {
            if self.fail_first == 0 || call <= self.fail_first {
                return Err(failure.clone());
            }
        }
        let mut digest = Fnv::new();
        digest.write(request.instructions.as_bytes());
        let mut input_bytes = request.instructions.len();
        for item in &request.input {
            digest.write(item.id.as_bytes());
            digest.write(item.text.as_bytes());
            input_bytes += item.text.len();
        }
        let output = match self.fixtures.get(&request.task) {
            Some(fixture) => fixture.clone(),
            None => serde_json::json!({
                "relevant_context_ids": request.input.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(),
                "digest": format!("{:016x}", digest.finish()),
            }),
        };
        let output_bytes = output.to_string().len();
        Ok(IntelligenceResponse {
            schema_version: CONTRACT_VERSION,
            task: request.task,
            request_id: request.request_id,
            project_id: request.context.project_id,
            status: ResponseStatus::Completed,
            findings: Vec::new(),
            output: Some(output),
            usage: Usage {
                input_tokens: (input_bytes as u64 / 4).max(1),
                output_tokens: (output_bytes as u64 / 4).max(1),
                ..Usage::default()
            },
            execution: Execution {
                provider: self.provider_id().to_string(),
                model: MOCK_MODEL_ID.into(),
                ..Execution::default()
            },
        })
    }
}

/// FNV-1a, 64 bit: a fixed digest with no dependency and no random seed.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes.iter().chain(&[0xff]) {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

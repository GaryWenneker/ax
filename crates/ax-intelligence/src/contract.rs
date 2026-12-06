//! Versioned public contracts. JSON is camelCase and every top-level document
//! carries `schemaVersion`. The version is a major number: a higher one is
//! refused, and an unknown field in a document of this version is ignored.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::IntelligenceError;

pub const CONTRACT_VERSION: u32 = 1;

fn current() -> u32 {
    CONTRACT_VERSION
}

/// Parse a top-level contract document, checking `schemaVersion` first.
pub fn parse_versioned<T: DeserializeOwned>(text: &str) -> Result<T, IntelligenceError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|_| IntelligenceError::MalformedResponse("not valid JSON".into()))?;
    let found = value
        .as_object()
        .and_then(|object| object.get("schemaVersion"))
        .and_then(Value::as_u64)
        .filter(|version| *version >= 1)
        .ok_or_else(|| {
            IntelligenceError::MalformedResponse(
                "schemaVersion is missing or not a positive integer".into(),
            )
        })?;
    if found > u64::from(CONTRACT_VERSION) {
        return Err(IntelligenceError::UnsupportedSchemaVersion {
            found,
            supported: CONTRACT_VERSION,
        });
    }
    serde_json::from_value(value).map_err(|error| {
        IntelligenceError::MalformedResponse(format!("does not match the contract: {error}"))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    ContextValidation,
    NeuralRerank,
    QueryExpansion,
    MemoryAnalysis,
    SpecificationValidation,
    PlanValidation,
    ReplayValidation,
    CodeAnalysis,
    Prediction,
    AgentMatch,
    Embedding,
    Evaluation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataClass {
    Public,
    Internal,
    Confidential,
    Restricted,
    Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExecutionProfile {
    Deterministic,
    Local,
    Fast,
    Balanced,
    Reasoning,
    LongContext,
    Embedding,
    Custom,
}

/// One piece of text a request may show a model. `id` is the only handle a
/// response may cite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextItem {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<DataClass>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub text: String,
    /// True for a rule or instruction that optimisation may never drop.
    #[serde(default)]
    pub mandatory: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
}

/// Who asks, and where. Filled by the surface (CLI, MCP, REST), never by a model.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionContext {
    pub project_id: String,
    #[serde(default)]
    pub tenant_id: String,
    #[serde(default)]
    pub principal: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    /// "primary", "replica" or "standalone".
    #[serde(default)]
    pub node_role: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceRequest {
    #[serde(default = "current")]
    pub schema_version: u32,
    pub request_id: String,
    pub task: TaskKind,
    pub profile: ExecutionProfile,
    pub context: ExecutionContext,
    /// Written by ax. Never built from retrieved text.
    pub instructions: String,
    #[serde(default)]
    pub input: Vec<ContextItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    pub max_output_tokens: u32,
    pub deadline_ms: u64,
    #[serde(default)]
    pub generation: GenerationParams,
    pub prompt_version: String,
    /// The model the router chose. Empty until the engine fills it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponseStatus {
    Completed,
    Degraded,
    Blocked,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

/// `Confirmed` is set by code after a deterministic check. It is never copied
/// from a model's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingStatus {
    Confirmed,
    Suspected,
    Recommendation,
    InsufficientEvidence,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceEvidence {
    pub source_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub severity: Severity,
    #[serde(rename = "type")]
    pub kind: String,
    pub status: FindingStatus,
    pub description: String,
    #[serde(default)]
    pub source_ids: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<IntelligenceEvidence>,
    #[serde(default)]
    pub recommended_action: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub reasoning_tokens: u64,
    #[serde(default)]
    pub estimated_cost: f64,
    #[serde(default)]
    pub actual_cost: Option<f64>,
    #[serde(default)]
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Execution {
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub cached: bool,
    #[serde(default)]
    pub latency_ms: u64,
    /// One line per routing step, for the explanation.
    #[serde(default)]
    pub routing: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceResponse {
    #[serde(default = "current")]
    pub schema_version: u32,
    pub task: TaskKind,
    pub request_id: String,
    pub project_id: String,
    pub status: ResponseStatus,
    #[serde(default)]
    pub findings: Vec<Finding>,
    /// The validated structured answer of the task, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Value>,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub execution: Execution,
}

/// What a capability is, as configuration and the router see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceTask {
    pub kind: TaskKind,
    pub capability: String,
    pub profile: ExecutionProfile,
    /// Name of the deterministic fallback, e.g. "existing_context_resolver".
    pub fallback: String,
}

/// `None` means the documentation does not say. Unknown is never read as yes,
/// and an unknown price is never read as free.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCapabilities {
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub structured_output: Option<bool>,
    pub json_schema: Option<bool>,
    pub reasoning: Option<bool>,
    pub embeddings: Option<bool>,
    pub streaming: Option<bool>,
    pub batch: Option<bool>,
    pub prompt_caching: Option<bool>,
    /// Per million tokens, in `price_currency`.
    pub input_price: Option<f64>,
    pub output_price: Option<f64>,
    pub reasoning_price: Option<f64>,
    #[serde(default)]
    pub price_currency: String,
    #[serde(default)]
    pub regions: Vec<String>,
    pub requests_per_minute: Option<u64>,
    pub data_retention: Option<String>,
    pub auth: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDescriptor {
    pub provider_id: String,
    pub model_id: String,
    #[serde(default)]
    pub model_version: String,
    #[serde(default)]
    pub capabilities: ModelCapabilities,
    /// "provider", "override" or "preset".
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCapabilities {
    pub model_discovery: bool,
    pub embeddings: bool,
    pub local: bool,
    /// Always false in this contract version: ax does not stream.
    pub streaming: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetPolicy {
    /// "user", "project", "provider", "model", "capability" or "task".
    pub scope: String,
    pub scope_id: String,
    /// "day" or "month".
    pub period: String,
    pub limit: f64,
    pub currency: String,
    pub hard: bool,
    #[serde(default)]
    pub warn_at: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligencePolicy {
    #[serde(default = "current")]
    pub schema_version: u32,
    pub policy_version: String,
    pub external_processing: bool,
    pub allow_internal: bool,
    #[serde(default)]
    pub allow_confidential: Vec<String>,
    #[serde(default)]
    pub provider_allowlist: Vec<String>,
    #[serde(default)]
    pub model_allowlist: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    pub max_request_bytes: u64,
    pub max_response_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceProposal {
    #[serde(default = "current")]
    pub schema_version: u32,
    pub proposal_id: String,
    pub project_id: String,
    /// "memory", "spec", "plan", "strategy" ...
    pub target_kind: String,
    pub target_id: String,
    pub original: String,
    pub proposed: String,
    pub reason: String,
    #[serde(default)]
    pub evidence: Vec<IntelligenceEvidence>,
    pub expected_impact: String,
    /// The permission a person needs to apply it.
    pub requires: String,
    pub rollback: String,
    /// "pending", "approved", "rejected", "revision_requested", "rolled_back".
    pub status: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluationResult {
    #[serde(default = "current")]
    pub schema_version: u32,
    pub evaluation_id: String,
    pub capability: String,
    pub dataset_hash: String,
    pub split: String,
    pub strategy_version: String,
    pub provider: String,
    pub model: String,
    /// Metric name to value.
    pub metrics: std::collections::BTreeMap<String, f64>,
    pub sample_count: u64,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceAuditEvent {
    #[serde(default = "current")]
    pub schema_version: u32,
    pub request_id: String,
    pub project_id: String,
    pub principal: String,
    pub task: TaskKind,
    /// The pipeline step that ended the request.
    pub ended_at_step: String,
    pub outcome: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub cached: bool,
    #[serde(default)]
    pub dropped_evidence_ids: u32,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceJob {
    #[serde(default = "current")]
    pub schema_version: u32,
    pub job_id: String,
    pub project_id: String,
    pub capability: String,
    /// "queued", "running", "succeeded", "failed", "cancelled".
    pub state: String,
    pub idempotency_key: String,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub fencing: u64,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelligenceFeedback {
    #[serde(default = "current")]
    pub schema_version: u32,
    pub request_id: String,
    pub project_id: String,
    /// "accepted", "rejected", "corrected", "outcome".
    pub kind: String,
    #[serde(default)]
    pub item_ids: Vec<String>,
    #[serde(default)]
    pub note: String,
    pub at_ms: i64,
}

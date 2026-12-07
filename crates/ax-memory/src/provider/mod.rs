//! Memory provider abstraction (AX-SPEC-INTELLIGENCE-001 P02.C–E, ADR-004).
//!
//! A [`MemoryProvider`] wraps one of the existing retrieval paths of this
//! crate and describes its answer with [`ProviderQuery`] / [`ProviderResult`]
//! metadata. Nothing here adds a table or a store: every provider reads the
//! project's own memory database through the pool it is given, so a query
//! can only see the rows of the project that pool belongs to.
//!
//! Providers:
//! - [`LexicalProvider`]: FTS5 bm25 ranking.
//! - [`SemanticProvider`]: local hashed-embedding cosine ranking (hot) and
//!   sqlite-vec KNN (archive).
//! - [`StructuralProvider`]: personalized PageRank over memory anchors.
//! - [`HybridProvider`]: today's recall (`recall_scoped`), unchanged.
//! - [`LearnedProvider`]: a stub. Learned memory is advisory: it may only
//!   ever produce [`ClaimStatus::Hypothesis`] claims, and it is not
//!   implemented yet.
//!
//! Running providers safely and deciding which ones are active:
//! - [`ProviderExecutor`] (`executor`): per-call timeout, cancellation,
//!   a circuit breaker per provider id (`breaker`), bounded concurrency and a
//!   deterministic degradation order.
//! - [`MemoryProvidersConfig`] (`config`): the `memoryProviders` key of
//!   `~/.ax/config.json` and `<project root>/ax.json` (ADR-007). The layer is
//!   opt-in, the machine decides and a project may only restrict.
//!
//! Routing `ax_recall` and preflight retrieval through this layer
//! ([`route()`], [`route_recall`], [`route_prompt_memories`], P12.E): opt-in
//! and off by default, `hybrid → lexical` only, falling back to today's
//! retrieval on any failure. `learned` is never routed.

mod breaker;
mod config;
mod executor;
mod hybrid;
mod learned;
mod lexical;
mod route;
mod semantic;
mod structural;

#[cfg(test)]
mod tests;

pub use breaker::{Admission, BreakerBook, BreakerSettings, BreakerState, Clock, SystemClock};
pub use config::{
    load as load_config, permit, resolve as resolve_config, CallerScope, LoadedConfig,
    MemoryProvidersConfig, ProviderSwitches, ResolvedProject, CONFIG_KEY, CONFIG_SCHEMA_VERSION,
};
pub use executor::{
    Attempt, AttemptStatus, CancelToken, ExecuteError, ExecutionOutcome, ProviderExecutor,
};
pub use hybrid::HybridProvider;
pub use learned::LearnedProvider;
pub use lexical::LexicalProvider;
pub use route::{
    route, route_prompt_memories, route_recall, RouteAttempt, RouteMeta, Routed, Router,
    ROUTED_KINDS,
};
pub use semantic::SemanticProvider;
pub use structural::StructuralProvider;

use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use ax_utils::errors::AxError;

use crate::store::HotSet;

/// Version of the provider metadata documents ([`ProviderQuery`], [`ProviderResult`]).
pub const PROVIDER_SCHEMA_VERSION: u32 = 1;

/// Version of the provider implementations in this crate.
pub const PROVIDER_VERSION: &str = "1";

fn schema_version_v1() -> u32 {
    PROVIDER_SCHEMA_VERSION
}

/// A boxed `Send` future, so the trait stays object safe without a new dependency.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Which project a query is for. The pool passed to
/// [`MemoryProvider::retrieve`] decides which rows are visible; this is the
/// label that names it (ADR-008: the replication project id when known, the
/// local root only as an alias). It is the caller's claim, not authority:
/// [`permit`] checks it against the server-resolved [`ResolvedProject`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRef {
    /// Replication project id, when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Canonical local root, as an alias only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_alias: Option<String>,
}

/// Why a query is made. Metadata, except that [`QueryPurpose::Preflight`]
/// always ranks only what preflight may inject.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueryPurpose {
    #[default]
    Recall,
    Preflight,
    Explore,
    Verification,
    Other,
}

/// How fresh the answer must be.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Freshness {
    /// Point-in-time retrieval. No provider supports it yet; a query that sets
    /// it is refused with [`ProviderError::Unsupported`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of_ms: Option<i64>,
    /// Search the archive tier (t3) instead of the hot tiers.
    #[serde(default)]
    pub include_archive: bool,
}

/// One retrieval request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderQuery {
    #[serde(default = "schema_version_v1")]
    pub schema_version: u32,
    #[serde(default)]
    pub project: ProjectRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default)]
    pub purpose: QueryPurpose,
    #[serde(default)]
    pub text: String,
    /// Project-relative files the caller has open or is asking about.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub freshness: Freshness,
    pub limit: usize,
}

impl Default for ProviderQuery {
    fn default() -> Self {
        Self {
            schema_version: PROVIDER_SCHEMA_VERSION,
            project: ProjectRef::default(),
            session: None,
            purpose: QueryPurpose::default(),
            text: String::new(),
            files: Vec::new(),
            freshness: Freshness::default(),
            limit: 10,
        }
    }
}

impl ProviderQuery {
    /// A recall query for `text` with `limit` results and everything else default.
    pub fn new(text: impl Into<String>, limit: usize) -> Self {
        Self {
            text: text.into(),
            limit,
            ..Self::default()
        }
    }
}

/// What a provider ranks by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderKind {
    Lexical,
    Semantic,
    Structural,
    Hybrid,
    Learned,
}

impl ProviderKind {
    /// Every kind, in declaration order.
    pub const ALL: [ProviderKind; 5] = [
        ProviderKind::Lexical,
        ProviderKind::Semantic,
        ProviderKind::Structural,
        ProviderKind::Hybrid,
        ProviderKind::Learned,
    ];

    /// Learned output is advisory: hypotheses to verify, never authority.
    pub fn is_advisory(self) -> bool {
        matches!(self, ProviderKind::Learned)
    }

    /// The camelCase name used in metadata and configuration.
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::Lexical => "lexical",
            ProviderKind::Semantic => "semantic",
            ProviderKind::Structural => "structural",
            ProviderKind::Hybrid => "hybrid",
            ProviderKind::Learned => "learned",
        }
    }

    /// The kind named `name`, if any.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

/// Who answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub id: String,
    pub kind: ProviderKind,
    pub version: String,
    /// The embedder or model the ranking depends on, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_version: Option<String>,
    /// True when the provider sends query text or memory outside this
    /// machine. External providers are refused (`prohibited`) unless the
    /// machine configuration sets `allowExternal`. Every provider in this
    /// crate is local.
    #[serde(default)]
    pub external: bool,
}

/// Whether a provider can answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Availability {
    Available,
    Disabled,
    Unavailable { reason: String },
    Unimplemented,
}

impl Availability {
    pub fn is_available(&self) -> bool {
        matches!(self, Availability::Available)
    }
}

/// Where a piece of evidence points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceSource {
    MemoryRow,
    Anchor,
    File,
    Symbol,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub source: EvidenceSource,
    pub reference: String,
}

impl Evidence {
    pub fn memory_row(id: impl Into<String>) -> Self {
        Self {
            source: EvidenceSource::MemoryRow,
            reference: id.into(),
        }
    }

    pub fn file(path: impl Into<String>) -> Self {
        Self {
            source: EvidenceSource::File,
            reference: path.into(),
        }
    }
}

/// One ranked memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderItem {
    pub memory_id: String,
    /// Provider-specific score; higher is better. Not comparable across providers.
    pub score: f64,
    /// Zero-based position in this result.
    pub rank: usize,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaimStatus {
    Hypothesis,
    Verified,
    Rejected,
}

/// A statement a provider makes beyond ranking (learned memory). It starts as
/// a hypothesis; only verification against current source records (P10) may
/// change that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub text: String,
    pub status: ClaimStatus,
    pub evidence: Vec<Evidence>,
}

impl Claim {
    /// The only constructor providers use: every claim begins as a hypothesis.
    pub fn hypothesis(text: impl Into<String>, evidence: Vec<Evidence>) -> Self {
        Self {
            text: text.into(),
            status: ClaimStatus::Hypothesis,
            evidence,
        }
    }
}

/// One provider's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderResult {
    #[serde(default = "schema_version_v1")]
    pub schema_version: u32,
    pub provider: ProviderInfo,
    pub availability: Availability,
    pub items: Vec<ProviderItem>,
    #[serde(default)]
    pub claims: Vec<Claim>,
    /// True when the answer is partial (part of the ranking could not run).
    #[serde(default)]
    pub degraded: bool,
    pub elapsed_ms: u64,
}

/// Provider failures, with stable codes aligned to the ADR-002 taxonomy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// The provider cannot answer this kind of query (or is not implemented).
    Unsupported { reason: String },
    /// Switched off by configuration.
    Disabled { reason: String },
    /// A runtime dependency is missing (extension, table, model).
    Unavailable { reason: String },
    /// The caller could not be identified.
    Unauthenticated { reason: String },
    /// The caller may not read this project's memory.
    Unauthorised { reason: String },
    /// Forbidden by policy whoever asks (an external provider without `allowExternal`).
    Prohibited { reason: String },
    /// The query itself is malformed.
    Invalid { reason: String },
    /// The request conflicts with the current state.
    Conflict { reason: String },
    /// Timed out; whether work happened is unknown.
    TimeoutUncertain { reason: String },
    /// Anything else, such as a database error.
    Internal { message: String },
}

impl ProviderError {
    /// Every code [`ProviderError::code`] can return. These are the ten codes
    /// of the ADR-002 taxonomy (`ax_remote_client::capability::ErrorCode`),
    /// which this crate cannot depend on; `ax-mcp` tests that both agree.
    /// [`ExecuteError::code`] and the executor's attempt codes use this set too.
    pub const CODES: [&'static str; 10] = [
        "unsupported",
        "disabled",
        "unavailable",
        "unauthenticated",
        "unauthorised",
        "prohibited",
        "invalid",
        "conflict",
        "timeout_uncertain",
        "internal",
    ];

    /// Stable machine-readable code, one of [`ProviderError::CODES`].
    pub fn code(&self) -> &'static str {
        match self {
            ProviderError::Unsupported { .. } => "unsupported",
            ProviderError::Disabled { .. } => "disabled",
            ProviderError::Unavailable { .. } => "unavailable",
            ProviderError::Unauthenticated { .. } => "unauthenticated",
            ProviderError::Unauthorised { .. } => "unauthorised",
            ProviderError::Prohibited { .. } => "prohibited",
            ProviderError::Invalid { .. } => "invalid",
            ProviderError::Conflict { .. } => "conflict",
            ProviderError::TimeoutUncertain { .. } => "timeout_uncertain",
            ProviderError::Internal { .. } => "internal",
        }
    }

    fn detail(&self) -> &str {
        match self {
            ProviderError::Unsupported { reason }
            | ProviderError::Disabled { reason }
            | ProviderError::Unavailable { reason }
            | ProviderError::Unauthenticated { reason }
            | ProviderError::Unauthorised { reason }
            | ProviderError::Prohibited { reason }
            | ProviderError::Invalid { reason }
            | ProviderError::Conflict { reason }
            | ProviderError::TimeoutUncertain { reason } => reason,
            ProviderError::Internal { message } => message,
        }
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.detail())
    }
}

impl std::error::Error for ProviderError {}

impl From<AxError> for ProviderError {
    fn from(error: AxError) -> Self {
        ProviderError::Internal {
            message: error.to_string(),
        }
    }
}

/// Which hot rows a provider ranks, outside preflight.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RecallScope {
    /// What preflight may inject; also what `ax_recall` free text ranks today.
    #[default]
    Injectable,
    /// Every hot kind except candidates (`ax_memory::recall`).
    All,
}

impl RecallScope {
    /// The hot set for `purpose`. Preflight never ranks recall-only kinds.
    pub(crate) fn hot_set(self, purpose: QueryPurpose) -> HotSet {
        match (purpose, self) {
            (QueryPurpose::Preflight, _) | (_, RecallScope::Injectable) => HotSet::Injectable,
            (_, RecallScope::All) => HotSet::All,
        }
    }
}

/// A retrieval provider over one project's memory database.
///
/// Implementations wrap existing retrieval and add no store. A provider whose
/// [`ProviderKind::is_advisory`] is true returns hypotheses only; callers must
/// verify them before use and must never require one to be present.
pub trait MemoryProvider: Send + Sync {
    fn info(&self) -> ProviderInfo;

    /// What the provider knows without touching the database.
    fn availability(&self) -> Availability;

    /// Rank memories in the project database behind `pool`.
    fn retrieve<'a>(
        &'a self,
        pool: &'a SqlitePool,
        query: &'a ProviderQuery,
    ) -> BoxFuture<'a, Result<ProviderResult, ProviderError>>;

    /// Advisory providers (learned memory) are never authoritative.
    fn is_advisory(&self) -> bool {
        self.info().kind.is_advisory()
    }
}

/// Refuse what no provider supports yet.
pub(crate) fn check_query(query: &ProviderQuery) -> Result<(), ProviderError> {
    if query.freshness.as_of_ms.is_some() {
        return Err(ProviderError::Unsupported {
            reason: "point-in-time retrieval (freshness.asOfMs) is not supported".into(),
        });
    }
    Ok(())
}

/// Items for an id ranking, best first, scored by reciprocal rank.
pub(crate) fn ranked_items(ids: Vec<String>, limit: usize) -> Vec<ProviderItem> {
    ids.into_iter()
        .take(limit)
        .enumerate()
        .map(|(rank, id)| ProviderItem {
            score: crate::embed::rrf_score(rank),
            rank,
            evidence: vec![Evidence::memory_row(id.clone())],
            memory_id: id,
        })
        .collect()
}

pub(crate) fn elapsed_ms(start: std::time::Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// A complete, non-degraded result.
pub(crate) fn available_result(
    provider: ProviderInfo,
    items: Vec<ProviderItem>,
    start: std::time::Instant,
) -> ProviderResult {
    ProviderResult {
        schema_version: PROVIDER_SCHEMA_VERSION,
        provider,
        availability: Availability::Available,
        items,
        claims: Vec::new(),
        degraded: false,
        elapsed_ms: elapsed_ms(start),
    }
}

//! Fallback under injected failures (P15.E). Owned by round R06, which
//! injects failing and hanging provider doubles and an open breaker
//! through `ax_memory::provider::ProviderExecutor`, as `ax-mcp`'s
//! `parity_matrix.rs` does, and counts how often recall falls back.
//! R01 fixes the fault names.
//!
//! Each measured call is `ax_memory::provider::route` with a router whose
//! executor runs two provider doubles (hybrid, then lexical) and with
//! today's recall (`ax_memory::search`) as the fallback, which is how
//! `route_recall` serves `ax_recall` when provider routing is on. A call
//! that returns today's answer with `providers.fallback` set fell back; a
//! call that returns an error to the caller is an error. The added latency
//! is the faulted call against the same request with routing off (today's
//! path alone), interleaved call by call.
//!
//! - [`InjectedFault::Error`]: both doubles fail at once. The breaker is
//!   set high enough that it never opens, so every call reaches the fault.
//! - [`InjectedFault::Hang`]: both doubles never answer; the executor's
//!   deadline (`timeout_ms`) cuts them off. The breaker never opens.
//! - [`InjectedFault::OpenBreaker`]: both doubles' breakers are opened
//!   before the run, with a long cool-down, so no double is started.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use anyhow::anyhow;
use ax_memory::provider::{
    route, Availability, BoxFuture, Clock, MemoryProvider, MemoryProvidersConfig, ProviderError,
    ProviderInfo, ProviderKind, ProviderQuery, ProviderResult, ResolvedProject,
    Router as MemoryRouter, SystemClock, PROVIDER_VERSION,
};
use ax_memory::{Depth, SearchRequest};
use ax_training::evaluation::{summarise_latency, LatencySummary};
use ax_utils::errors::AxError;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// A fault injected into a provider call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InjectedFault {
    Error,
    Hang,
    OpenBreaker,
}

impl InjectedFault {
    pub const ALL: [InjectedFault; 3] = [
        InjectedFault::Error,
        InjectedFault::Hang,
        InjectedFault::OpenBreaker,
    ];
}

/// How recall behaved under one fault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackOutcome {
    pub fault: InjectedFault,
    pub calls: u64,
    /// Calls answered by the fallback path.
    pub fell_back: u64,
    /// Calls that returned an error to the caller.
    pub errors: u64,
}

impl FallbackOutcome {
    /// `fell_back / calls` (0 when no call ran).
    pub fn fallback_rate(&self) -> f64 {
        if self.calls == 0 {
            0.0
        } else {
            self.fell_back as f64 / self.calls as f64
        }
    }
}

/// The provider ids of the two doubles.
pub const HYBRID_DOUBLE: &str = "bench-fault-hybrid";
pub const LEXICAL_DOUBLE: &str = "bench-fault-lexical";

/// A provider double that fails or never answers, and counts its starts.
pub struct FaultProvider {
    id: &'static str,
    kind: ProviderKind,
    fault: InjectedFault,
    started: Arc<AtomicU64>,
}

impl FaultProvider {
    pub fn new(id: &'static str, kind: ProviderKind, fault: InjectedFault) -> Self {
        Self {
            id,
            kind,
            fault,
            started: Arc::new(AtomicU64::new(0)),
        }
    }

    /// How many times the executor started this double.
    pub fn started(&self) -> u64 {
        self.started.load(Ordering::SeqCst)
    }
}

impl MemoryProvider for FaultProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: self.id.to_string(),
            kind: self.kind,
            version: PROVIDER_VERSION.to_string(),
            model_version: None,
            external: false,
        }
    }

    fn availability(&self) -> Availability {
        Availability::Available
    }

    fn retrieve<'a>(
        &'a self,
        _pool: &'a SqlitePool,
        _query: &'a ProviderQuery,
    ) -> BoxFuture<'a, Result<ProviderResult, ProviderError>> {
        self.started.fetch_add(1, Ordering::SeqCst);
        match self.fault {
            InjectedFault::Hang => {
                Box::pin(std::future::pending::<Result<ProviderResult, ProviderError>>())
            }
            // An open breaker never lets the call through; were it started
            // anyway, it fails like the error double.
            InjectedFault::Error | InjectedFault::OpenBreaker => Box::pin(async {
                Err::<ProviderResult, ProviderError>(ProviderError::Internal {
                    message: "injected provider failure".into(),
                })
            }),
        }
    }
}

/// What a fallback run does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackConfig {
    /// Faulted calls per fault (each paired with one routing-off call).
    pub calls: u64,
    /// The executor's per-call deadline.
    pub timeout_ms: u64,
    /// The recall query (free text at hot depth, so routing applies).
    pub query: String,
    pub limit: usize,
}

impl Default for FallbackConfig {
    fn default() -> Self {
        Self {
            calls: 20,
            timeout_ms: 50,
            query: "retry lock".into(),
            limit: 5,
        }
    }
}

/// One fault's outcome and latency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FallbackMeasurement {
    pub outcome: FallbackOutcome,
    pub fallback_rate: f64,
    /// Fallback answers identical (same ids, same order) to routing off.
    pub same_answer_as_off: u64,
    /// Starts of the doubles over the run (0 for an open breaker).
    pub providers_started: u64,
    /// Routing off, today's path alone.
    pub baseline: LatencySummary,
    /// Routing on with the fault.
    pub faulted: LatencySummary,
    /// `faulted.p50_ms - baseline.p50_ms`.
    pub added_p50_ms: Option<f64>,
    /// `faulted.p95_ms - baseline.p95_ms`.
    pub added_p95_ms: Option<f64>,
    /// The order rule ([`FALLBACK_ORDER`]).
    #[serde(default)]
    pub order: String,
    /// Rounds that ran the routing-off call first (the rest ran the
    /// faulted call first).
    #[serde(default)]
    pub off_first_rounds: u64,
}

/// The counterbalancing rule of [`measure_fault`] (F04): the first side
/// alternates per round, routing off first in even rounds.
pub const FALLBACK_ORDER: &str =
    "alternating first side: round i runs routing off first when i is even, faulted first otherwise";

/// The routing configuration of a fault: routing on, hybrid then lexical,
/// the deadline of `config`, and a breaker that either never opens (error,
/// hang) or opens on one failure and stays open for an hour (open breaker).
pub fn fault_providers_config(fault: InjectedFault, timeout_ms: u64) -> MemoryProvidersConfig {
    let mut config = MemoryProvidersConfig {
        enabled: true,
        timeout_ms,
        order: vec![ProviderKind::Hybrid, ProviderKind::Lexical],
        ..MemoryProvidersConfig::default()
    };
    match fault {
        InjectedFault::Error | InjectedFault::Hang => {
            config.breaker.failures = 1_000;
        }
        InjectedFault::OpenBreaker => {
            config.breaker.failures = 1;
            config.breaker.cooldown_ms = 3_600_000;
        }
    }
    config
}

/// A router with its own executor for `fault` on the project at `root`.
pub fn fault_router(
    fault: InjectedFault,
    root: &std::path::Path,
    timeout_ms: u64,
) -> anyhow::Result<MemoryRouter> {
    let resolved = ResolvedProject {
        replication_id: None,
        canonical_root: root.to_string_lossy().into_owned(),
    };
    MemoryRouter::from_config(fault_providers_config(fault, timeout_ms), resolved)
        .ok_or_else(|| anyhow!("routing did not switch on"))
}

/// Open the breaker of each provider id on `router`'s executor: record as
/// many failures as its settings need. Returns whether every breaker reads
/// as open afterwards.
pub fn open_breakers(router: &MemoryRouter, provider_ids: &[&str]) -> bool {
    let breakers = router.executor().breakers();
    let failures = breakers.settings().failures.max(1);
    let clock = SystemClock;
    for id in provider_ids {
        for _ in 0..failures {
            if let Some(admission) = breakers.admit(id, clock.now_ms()) {
                admission.failure(clock.now_ms());
            }
        }
    }
    provider_ids
        .iter()
        .all(|id| breakers.state(id, clock.now_ms()) == ax_memory::provider::BreakerState::Open)
}

async fn today_ids(pool: &SqlitePool, request: &SearchRequest) -> Result<Vec<String>, AxError> {
    Ok(ax_memory::search(pool, request)
        .await?
        .into_iter()
        .map(|hit| hit.memory.id)
        .collect())
}

async fn provider_ids(result: ProviderResult) -> Result<Vec<String>, AxError> {
    Ok(result
        .items
        .into_iter()
        .map(|item| item.memory_id)
        .collect())
}

fn elapsed_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1_000.0
}

fn difference(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    Some(a? - b?)
}

/// Measure recall on `pool` (the project at `root`) under `fault`: one
/// routing-off call and one faulted call per round, `config.calls` rounds,
/// the first side alternating per round ([`FALLBACK_ORDER`]).
pub async fn measure_fault(
    pool: &SqlitePool,
    root: &std::path::Path,
    fault: InjectedFault,
    config: &FallbackConfig,
) -> anyhow::Result<FallbackMeasurement> {
    let router = fault_router(fault, root, config.timeout_ms)?;
    let hybrid = FaultProvider::new(HYBRID_DOUBLE, ProviderKind::Hybrid, fault);
    let lexical = FaultProvider::new(LEXICAL_DOUBLE, ProviderKind::Lexical, fault);
    if fault == InjectedFault::OpenBreaker
        && !open_breakers(&router, &[HYBRID_DOUBLE, LEXICAL_DOUBLE])
    {
        anyhow::bail!("the breakers of the provider doubles did not open");
    }
    let providers: [&dyn MemoryProvider; 2] = [&hybrid, &lexical];
    let request = SearchRequest {
        query: config.query.clone(),
        depth: Depth::Hot,
        limit: config.limit,
        ..SearchRequest::default()
    };
    let request = &request;
    let query = ProviderQuery::new(config.query.clone(), config.limit.max(1));

    let mut outcome = FallbackOutcome {
        fault,
        calls: 0,
        fell_back: 0,
        errors: 0,
    };
    let mut same_answer_as_off = 0;
    let mut baseline_ms = Vec::new();
    let mut faulted_ms = Vec::new();
    let mut off_first_rounds = 0u64;
    for round in 0..config.calls {
        let off_first = round % 2 == 0;
        if off_first {
            off_first_rounds += 1;
        }
        let mut off = None;
        let mut on = None;
        let sides = if off_first {
            [false, true]
        } else {
            [true, false]
        };
        for faulted in sides {
            if faulted {
                let start = Instant::now();
                let result = route(
                    Some(&router),
                    &providers,
                    pool,
                    &query,
                    move || today_ids(pool, request),
                    provider_ids,
                )
                .await;
                faulted_ms.push(elapsed_ms(start));
                on = Some(result);
            } else {
                let start = Instant::now();
                let result = route(
                    None,
                    &providers,
                    pool,
                    &query,
                    move || today_ids(pool, request),
                    provider_ids,
                )
                .await;
                baseline_ms.push(elapsed_ms(start));
                off = Some(
                    result
                        .map_err(|e| anyhow!("recall with routing off: {e}"))?
                        .value,
                );
            }
        }
        let (Some(off), Some(on)) = (off, on) else {
            anyhow::bail!("a fallback round did not run both sides");
        };
        outcome.calls += 1;
        match on {
            Ok(routed) => {
                if routed.providers.as_ref().is_some_and(|meta| meta.fallback) {
                    outcome.fell_back += 1;
                    if routed.value == off {
                        same_answer_as_off += 1;
                    }
                }
            }
            Err(_) => outcome.errors += 1,
        }
    }
    let baseline = summarise_latency(&baseline_ms);
    let faulted = summarise_latency(&faulted_ms);
    Ok(FallbackMeasurement {
        fallback_rate: outcome.fallback_rate(),
        outcome,
        same_answer_as_off,
        providers_started: hybrid.started() + lexical.started(),
        added_p50_ms: difference(faulted.p50_ms, baseline.p50_ms),
        added_p95_ms: difference(faulted.p95_ms, baseline.p95_ms),
        baseline,
        faulted,
        order: FALLBACK_ORDER.to_string(),
        off_first_rounds,
    })
}

/// [`measure_fault`] for every [`InjectedFault`], in [`InjectedFault::ALL`]
/// order.
pub async fn measure_all(
    pool: &SqlitePool,
    root: &std::path::Path,
    config: &FallbackConfig,
) -> anyhow::Result<Vec<FallbackMeasurement>> {
    let mut out = Vec::new();
    for fault in InjectedFault::ALL {
        out.push(measure_fault(pool, root, fault, config).await?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn memory_pool() -> (tempfile::TempDir, ax_db::Database) {
        let dir = tempfile::tempdir().unwrap();
        let ax_dir = dir.path().join(".ax");
        std::fs::create_dir_all(&ax_dir).unwrap();
        let db = ax_db::Database::open(&ax_dir.join("ax.db")).await.unwrap();
        for (title, body) in [
            (
                "Retry locked database writes",
                "Wrap every write in retry_locked so a busy lock does not fail the turn.",
            ),
            (
                "Lock order for the vault",
                "Take the vault lock before the index lock to avoid a retry storm.",
            ),
            ("Theme colours", "The theme uses tokens for every colour."),
        ] {
            ax_memory::remember(
                db.pool(),
                ax_memory::RememberInput {
                    title: title.into(),
                    body: body.into(),
                    kind: Some("decision".into()),
                    source: Some("ax-bench".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        (dir, db)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn failing_and_hanging_provider_fall_back() {
        let (dir, db) = memory_pool().await;
        let config = FallbackConfig {
            calls: 4,
            timeout_ms: 50,
            ..FallbackConfig::default()
        };
        let measured = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            measure_all(db.pool(), dir.path(), &config),
        )
        .await
        .expect("a hanging provider is cut off by the deadline")
        .unwrap();
        assert_eq!(measured.len(), 3);
        for m in &measured {
            let o = &m.outcome;
            assert_eq!(o.calls, 4, "{m:?}");
            assert_eq!(o.fell_back, 4, "every call falls back: {m:?}");
            assert_eq!(o.errors, 0, "no error reaches the caller: {m:?}");
            assert_eq!(m.fallback_rate, 1.0, "{m:?}");
            assert_eq!(
                m.same_answer_as_off, 4,
                "the fallback is today's answer: {m:?}"
            );
            assert_eq!(m.baseline.samples, 4);
            assert_eq!(m.off_first_rounds, 2, "the first side alternates: {m:?}");
            assert_eq!(m.order, FALLBACK_ORDER);
            assert_eq!(m.faulted.samples, 4);
            assert!(
                m.added_p50_ms.is_some() && m.added_p95_ms.is_some(),
                "{m:?}"
            );
            match o.fault {
                InjectedFault::Error | InjectedFault::Hang => {
                    assert!(m.providers_started > 0, "the fault was reached: {m:?}")
                }
                InjectedFault::OpenBreaker => {
                    assert_eq!(
                        m.providers_started, 0,
                        "an open breaker sends nothing: {m:?}"
                    )
                }
            }
        }
        // A hang costs at least the deadline once the doubles are tried.
        let hang = measured
            .iter()
            .find(|m| m.outcome.fault == InjectedFault::Hang)
            .unwrap();
        assert!(
            hang.faulted.p50_ms.unwrap() >= config.timeout_ms as f64 * 0.9,
            "{hang:?}"
        );
    }
}

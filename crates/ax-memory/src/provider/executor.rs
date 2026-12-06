//! Running memory providers safely (P02.F).
//!
//! [`ProviderExecutor::execute`] tries the enabled providers in the
//! configured preference order and returns the first authoritative success:
//!
//! - Every call has a deadline (`timeoutMs`) that also covers the wait for a
//!   concurrency permit. Running out of time is `timeout_uncertain`; it never
//!   hangs.
//! - The caller may cancel through a [`CancelToken`]. A cancelled call returns
//!   promptly, is dropped mid-flight and is not counted against the provider.
//!   Its code is `timeout_uncertain` (see [`ExecuteError::code`]).
//! - A [`BreakerBook`] keeps one circuit breaker per provider id. Only
//!   `timeout_uncertain`, `unavailable` and `internal` answers count as
//!   failures; other refusals (`unsupported`, `invalid`, ...) are answers and
//!   neither count nor reset. A permit timeout is the executor's own limit and
//!   is not counted either. Each call holds the breaker's [`Admission`]
//!   guard, so a call whose `execute` future is dropped mid-flight releases a
//!   held half-open probe instead of leaving the breaker open.
//! - Degradation is deterministic: the attempt order depends only on the
//!   configured order and the order of the providers passed in, and a provider
//!   is skipped (switched off, external without `allowExternal`, not
//!   available, breaker open) with a recorded code. Any success that is not
//!   the first preference is marked `degraded`.
//! - Learned (advisory) providers are never required and never the sole
//!   basis of an authoritative answer: their results are kept as advisory,
//!   every claim is forced to a hypothesis, and if nothing else succeeds the
//!   outcome is returned with `authoritative = false` and `degraded = true`.
//!
//! The executor runs only when the layer is enabled and [`permit`] accepts
//! the caller for the server-resolved project ([`ResolvedProject`]).
//!
//! Configurations built in code are clamped like loaded ones:
//! `maxConcurrency` to 1..=64, and a deadline that would overflow the clock
//! falls back to the loader's longest timeout (60 s).

use std::sync::Arc;
use std::time::Duration;

use sqlx::SqlitePool;
use tokio::sync::{watch, Semaphore};
use tokio::time::{timeout_at, Instant};

use super::config::{
    permit, CallerScope, MemoryProvidersConfig, ResolvedProject, MAX_CONCURRENCY, MAX_TIMEOUT_MS,
};
use super::{
    Admission, Availability, BreakerBook, ClaimStatus, Clock, MemoryProvider, ProviderError,
    ProviderInfo, ProviderKind, ProviderQuery, ProviderResult, SystemClock,
};

/// Cooperative cancellation for one or more executions. Cloning shares the
/// token; once cancelled it stays cancelled.
#[derive(Clone)]
pub struct CancelToken {
    sender: Arc<watch::Sender<bool>>,
}

impl std::fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CancelToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        let (sender, _receiver) = watch::channel(false);
        Self {
            sender: Arc::new(sender),
        }
    }

    pub fn cancel(&self) {
        self.sender.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.sender.borrow()
    }

    /// Completes once the token is cancelled (at once if it already is).
    pub async fn cancelled(&self) {
        let mut receiver = self.sender.subscribe();
        // The sender lives as long as `self`, so this only ends by cancellation.
        let _ = receiver.wait_for(|cancelled| *cancelled).await;
    }
}

/// What happened to one provider during an execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptStatus {
    Succeeded,
    /// Called and failed; `code` says how.
    Failed,
    /// Not called; `code` says why.
    Skipped,
    /// The caller cancelled while this call ran.
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub provider_id: String,
    pub kind: ProviderKind,
    pub status: AttemptStatus,
    /// ADR-002 code for a failure or skip; `None` on success and cancellation.
    pub code: Option<&'static str>,
    pub detail: Option<String>,
}

impl Attempt {
    fn new(info: &ProviderInfo, status: AttemptStatus) -> Self {
        Self {
            provider_id: info.id.clone(),
            kind: info.kind,
            status,
            code: None,
            detail: None,
        }
    }

    fn with_code(
        info: &ProviderInfo,
        status: AttemptStatus,
        code: &'static str,
        detail: String,
    ) -> Self {
        Self {
            code: Some(code),
            detail: Some(detail),
            ..Self::new(info, status)
        }
    }
}

/// A successful execution.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionOutcome {
    /// The answer. Its `degraded` flag is set whenever `degraded` is.
    pub result: ProviderResult,
    /// Every provider in attempt order, including skipped ones.
    pub attempts: Vec<Attempt>,
    /// True when the answer did not come from the first preference, or the
    /// provider itself reported a partial answer.
    pub degraded: bool,
    /// False when the answer came from an advisory (learned) provider only.
    /// Such an answer is a hypothesis to verify, never authority.
    pub authoritative: bool,
    /// Advisory results gathered on the way, claims forced to hypotheses.
    pub advisory: Vec<ProviderResult>,
}

/// Why an execution produced no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecuteError {
    /// Refused before any provider ran: layer disabled, caller not permitted,
    /// or an invalid query.
    Refused(ProviderError),
    /// The caller cancelled. Not a provider failure. Its code is
    /// `timeout_uncertain`; see [`ExecuteError::code`].
    Cancelled { attempts: Vec<Attempt> },
    /// Every provider in the order failed or was skipped; `attempts` lists
    /// each one with its code, in order.
    Exhausted { attempts: Vec<Attempt> },
}

impl ExecuteError {
    /// Stable ADR-002 code: the refusal's own code, `timeout_uncertain` for a
    /// cancellation, or `unavailable` when no provider could answer. Every
    /// value is one of [`ProviderError::CODES`].
    ///
    /// Why a cancellation is `timeout_uncertain` (finding P02-F001): ADR-002
    /// has no separate cancellation code, and its `timeout_uncertain` is
    /// defined as "timed out or cancelled; whether it took effect is not
    /// known" (`ax_remote_client::capability::ErrorCode`). That is exactly
    /// the caller's position: a cancelled execution may have dropped a
    /// provider call mid-flight, so the caller cannot know how far it got,
    /// and no answer was produced. The ax-intelligence layer maps its own
    /// `cancelled` the same way (`ErrorCode::from_intelligence_code`).
    /// Providers only read, so nothing partial is persisted and retrying is
    /// safe, which is the retry advice `timeout_uncertain` already carries.
    /// The other candidates misdescribe it: `conflict` names a state clash,
    /// `unavailable` blames the providers (a cancellation is not counted
    /// against them), `internal` a fault in ax. The Rust variant stays
    /// [`ExecuteError::Cancelled`], so callers that need to tell a
    /// cancellation from a deadline still can.
    pub fn code(&self) -> &'static str {
        match self {
            ExecuteError::Refused(error) => error.code(),
            ExecuteError::Cancelled { .. } => "timeout_uncertain",
            ExecuteError::Exhausted { .. } => "unavailable",
        }
    }

    pub fn attempts(&self) -> &[Attempt] {
        match self {
            ExecuteError::Refused(_) => &[],
            ExecuteError::Cancelled { attempts } | ExecuteError::Exhausted { attempts } => attempts,
        }
    }
}

impl std::fmt::Display for ExecuteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExecuteError::Refused(error) => write!(f, "{error}"),
            ExecuteError::Cancelled { .. } => {
                write!(f, "timeout_uncertain: the caller cancelled")
            }
            ExecuteError::Exhausted { attempts } => {
                write!(f, "unavailable: no memory provider answered")?;
                for attempt in attempts {
                    write!(
                        f,
                        "; {} {}",
                        attempt.provider_id,
                        attempt.code.unwrap_or("ok")
                    )?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ExecuteError {}

/// How one call ended.
enum CallEnd {
    Answered(Result<ProviderResult, ProviderError>),
    Cancelled,
}

/// Whether an error says the provider is unhealthy (and feeds the breaker).
fn counts_as_failure(error: &ProviderError) -> bool {
    matches!(
        error,
        ProviderError::TimeoutUncertain { .. }
            | ProviderError::Unavailable { .. }
            | ProviderError::Internal { .. }
    )
}

/// The deadline `timeout_ms` from now. The timeout is clamped to the loader's
/// range (1..=`MAX_TIMEOUT_MS`) first, so an in-code config can never set a
/// deadline beyond the longest timeout, whatever the platform's `Instant`
/// range is; `checked_add` then only guards a clock at the end of its range.
fn deadline_after(timeout_ms: u64) -> Instant {
    let now = Instant::now();
    let timeout_ms = timeout_ms.clamp(1, MAX_TIMEOUT_MS);
    now.checked_add(Duration::from_millis(timeout_ms))
        .or_else(|| now.checked_add(Duration::from_millis(MAX_TIMEOUT_MS)))
        .unwrap_or(now)
}

/// Advisory output is never more than a hypothesis.
fn as_advisory(mut result: ProviderResult) -> ProviderResult {
    for claim in &mut result.claims {
        claim.status = ClaimStatus::Hypothesis;
    }
    result.degraded = true;
    result
}

/// Runs memory providers with a deadline, cancellation, a breaker per
/// provider and bounded concurrency.
pub struct ProviderExecutor {
    config: MemoryProvidersConfig,
    semaphore: Semaphore,
    breakers: BreakerBook,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for ProviderExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderExecutor")
            .field("config", &self.config)
            .field("available_permits", &self.semaphore.available_permits())
            .finish()
    }
}

impl ProviderExecutor {
    /// An executor on the wall clock.
    pub fn new(config: MemoryProvidersConfig) -> Self {
        Self::with_clock(config, Arc::new(SystemClock))
    }

    /// An executor whose breaker reads time from `clock` (tests). The
    /// concurrency limit is clamped to the loader's range, 1..=64.
    pub fn with_clock(config: MemoryProvidersConfig, clock: Arc<dyn Clock>) -> Self {
        Self {
            semaphore: Semaphore::new(config.max_concurrency.clamp(1, MAX_CONCURRENCY)),
            breakers: BreakerBook::new(config.breaker),
            config,
            clock,
        }
    }

    pub fn config(&self) -> &MemoryProvidersConfig {
        &self.config
    }

    pub fn breakers(&self) -> &BreakerBook {
        &self.breakers
    }

    /// The providers to try, in order: for each kind of the configured order,
    /// the providers of that kind in the order given. Kinds missing from the
    /// order are never tried. A pure function of its inputs.
    pub fn attempt_order<'p>(
        &self,
        providers: &[&'p dyn MemoryProvider],
    ) -> Vec<&'p dyn MemoryProvider> {
        let mut ordered = Vec::new();
        for kind in &self.config.order {
            for provider in providers {
                if provider.info().kind == *kind {
                    ordered.push(*provider);
                }
            }
        }
        ordered
    }

    /// The breaker admission for `provider`, or why it is not called. The
    /// admission holds the half-open probe when the breaker is half-open; it
    /// is released when dropped without a verdict.
    fn admit(
        &self,
        provider: &dyn MemoryProvider,
        info: &ProviderInfo,
    ) -> Result<Admission<'_>, (&'static str, String)> {
        if !self.config.providers.get(info.kind) {
            return Err(("disabled", "switched off by configuration".into()));
        }
        if info.external && !self.config.allow_external {
            return Err((
                "prohibited",
                "external providers need allowExternal in the machine configuration".into(),
            ));
        }
        match provider.availability() {
            Availability::Available => {}
            Availability::Disabled => return Err(("disabled", "provider is disabled".into())),
            Availability::Unavailable { reason } => return Err(("unavailable", reason)),
            Availability::Unimplemented => {
                return Err(("unsupported", "provider is not implemented".into()))
            }
        }
        self.breakers
            .admit(&info.id, self.clock.now_ms())
            .ok_or_else(|| ("unavailable", "circuit open".to_string()))
    }

    /// One call under the deadline, the semaphore and the cancel token,
    /// holding the breaker's `admission`. Every path settles the admission;
    /// if this future is dropped mid-call, dropping the admission releases it.
    async fn call(
        &self,
        provider: &dyn MemoryProvider,
        admission: Admission<'_>,
        pool: &SqlitePool,
        query: &ProviderQuery,
        cancel: &CancelToken,
    ) -> CallEnd {
        let deadline = deadline_after(self.config.timeout_ms);
        let acquired = tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            acquired = timeout_at(deadline, self.semaphore.acquire()) => Some(acquired),
        };
        let permit = match acquired {
            None => {
                admission.release();
                return CallEnd::Cancelled;
            }
            Some(Ok(Ok(permit))) => permit,
            Some(Ok(Err(_closed))) => {
                admission.release();
                return CallEnd::Answered(Err(ProviderError::Internal {
                    message: "executor semaphore closed".into(),
                }));
            }
            Some(Err(_elapsed)) => {
                // The executor's own limit, not the provider's fault.
                admission.release();
                return CallEnd::Answered(Err(ProviderError::TimeoutUncertain {
                    reason: format!("no concurrency permit within {} ms", self.config.timeout_ms),
                }));
            }
        };
        let answered = tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            answered = timeout_at(deadline, provider.retrieve(pool, query)) => Some(answered),
        };
        drop(permit);
        match answered {
            None => {
                admission.release();
                CallEnd::Cancelled
            }
            Some(Err(_elapsed)) => {
                admission.failure(self.clock.now_ms());
                CallEnd::Answered(Err(ProviderError::TimeoutUncertain {
                    reason: format!("no answer within {} ms", self.config.timeout_ms),
                }))
            }
            Some(Ok(Ok(result))) => {
                admission.success();
                CallEnd::Answered(Ok(result))
            }
            Some(Ok(Err(error))) => {
                if counts_as_failure(&error) {
                    admission.failure(self.clock.now_ms());
                } else {
                    admission.release();
                }
                CallEnd::Answered(Err(error))
            }
        }
    }

    /// Run `query` against `providers` (see the module documentation).
    /// `resolved` is the project the server resolved for this request and
    /// whose database `pool` is; `query.project` is only checked against it.
    pub async fn execute(
        &self,
        providers: &[&dyn MemoryProvider],
        pool: &SqlitePool,
        query: &ProviderQuery,
        resolved: &ResolvedProject,
        caller: &CallerScope,
        cancel: &CancelToken,
    ) -> Result<ExecutionOutcome, ExecuteError> {
        if !self.config.enabled {
            return Err(ExecuteError::Refused(ProviderError::Disabled {
                reason: "memory providers are not enabled (memoryProviders.enabled)".into(),
            }));
        }
        permit(query, resolved, caller).map_err(ExecuteError::Refused)?;

        let first_preference = self.config.order.first().copied();
        let mut attempts: Vec<Attempt> = Vec::new();
        let mut advisory: Vec<ProviderResult> = Vec::new();
        for (position, provider) in self.attempt_order(providers).into_iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(ExecuteError::Cancelled { attempts });
            }
            let info = provider.info();
            let admission = match self.admit(provider, &info) {
                Ok(admission) => admission,
                Err((code, detail)) => {
                    attempts.push(Attempt::with_code(
                        &info,
                        AttemptStatus::Skipped,
                        code,
                        detail,
                    ));
                    continue;
                }
            };
            match self.call(provider, admission, pool, query, cancel).await {
                CallEnd::Cancelled => {
                    attempts.push(Attempt::new(&info, AttemptStatus::Cancelled));
                    return Err(ExecuteError::Cancelled { attempts });
                }
                CallEnd::Answered(Err(error)) => {
                    attempts.push(Attempt::with_code(
                        &info,
                        AttemptStatus::Failed,
                        error.code(),
                        error.to_string(),
                    ));
                }
                CallEnd::Answered(Ok(result)) => {
                    attempts.push(Attempt::new(&info, AttemptStatus::Succeeded));
                    if provider.is_advisory() || info.kind.is_advisory() {
                        advisory.push(as_advisory(result));
                        continue;
                    }
                    let mut result = result;
                    let degraded =
                        position != 0 || first_preference != Some(info.kind) || result.degraded;
                    result.degraded = degraded;
                    return Ok(ExecutionOutcome {
                        result,
                        attempts,
                        degraded,
                        authoritative: true,
                        advisory,
                    });
                }
            }
        }
        if advisory.is_empty() {
            return Err(ExecuteError::Exhausted { attempts });
        }
        // Only advisory output: return it, but never as authority.
        let result = advisory.remove(0);
        Ok(ExecutionOutcome {
            result,
            attempts,
            degraded: true,
            authoritative: false,
            advisory,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{
        BoxFuture, Claim, ProjectRef, ProviderItem, PROVIDER_SCHEMA_VERSION, PROVIDER_VERSION,
    };
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    enum Behaviour {
        Answer,
        Fail(ProviderError),
        Slow(u64),
    }

    struct Fake {
        id: &'static str,
        kind: ProviderKind,
        external: bool,
        availability: Availability,
        behaviour: Behaviour,
        calls: AtomicUsize,
    }

    impl Fake {
        fn new(id: &'static str, kind: ProviderKind, behaviour: Behaviour) -> Self {
            Self {
                id,
                kind,
                external: false,
                availability: Availability::Available,
                behaviour,
                calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn result(&self) -> ProviderResult {
            ProviderResult {
                schema_version: PROVIDER_SCHEMA_VERSION,
                provider: self.info(),
                availability: Availability::Available,
                items: vec![ProviderItem {
                    memory_id: format!("{}-1", self.id),
                    score: 1.0,
                    rank: 0,
                    evidence: Vec::new(),
                }],
                claims: if self.kind == ProviderKind::Learned {
                    let mut claim = Claim::hypothesis("learned claim", Vec::new());
                    // A misbehaving provider: the executor must not pass this on.
                    claim.status = ClaimStatus::Verified;
                    vec![claim]
                } else {
                    Vec::new()
                },
                degraded: false,
                elapsed_ms: 0,
            }
        }
    }

    impl MemoryProvider for Fake {
        fn info(&self) -> ProviderInfo {
            ProviderInfo {
                id: self.id.into(),
                kind: self.kind,
                version: PROVIDER_VERSION.into(),
                model_version: None,
                external: self.external,
            }
        }

        fn availability(&self) -> Availability {
            self.availability.clone()
        }

        fn retrieve<'a>(
            &'a self,
            _pool: &'a SqlitePool,
            _query: &'a ProviderQuery,
        ) -> BoxFuture<'a, Result<ProviderResult, ProviderError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                match &self.behaviour {
                    Behaviour::Answer => Ok(self.result()),
                    Behaviour::Fail(error) => Err(error.clone()),
                    Behaviour::Slow(ms) => {
                        tokio::time::sleep(Duration::from_millis(*ms)).await;
                        Ok(self.result())
                    }
                }
            })
        }
    }

    struct FakeClock(AtomicI64);

    impl Clock for FakeClock {
        fn now_ms(&self) -> i64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn internal() -> ProviderError {
        ProviderError::Internal {
            message: "boom".into(),
        }
    }

    fn enabled() -> MemoryProvidersConfig {
        MemoryProvidersConfig {
            enabled: true,
            ..MemoryProvidersConfig::default()
        }
    }

    fn executor(config: MemoryProvidersConfig) -> ProviderExecutor {
        ProviderExecutor::with_clock(config, Arc::new(FakeClock(AtomicI64::new(10_000))))
    }

    fn pool() -> SqlitePool {
        // Never connected: fakes do not touch it.
        SqlitePool::connect_lazy("sqlite::memory:").unwrap()
    }

    fn query() -> ProviderQuery {
        let mut query = ProviderQuery::new("retry lock", 5);
        query.project = ProjectRef {
            id: Some("proj".into()),
            root_alias: Some("/work/proj".into()),
        };
        query
    }

    /// The project the server resolved; `query()` claims the same one.
    fn resolved() -> ResolvedProject {
        ResolvedProject {
            replication_id: Some("proj".into()),
            canonical_root: "/work/proj".into(),
        }
    }

    fn caller() -> CallerScope {
        CallerScope {
            project_ids: vec!["proj".into()],
            may_read_memory: true,
        }
    }

    fn summary(attempts: &[Attempt]) -> Vec<(String, AttemptStatus, Option<&'static str>)> {
        attempts
            .iter()
            .map(|a| (a.provider_id.clone(), a.status, a.code))
            .collect()
    }

    #[tokio::test]
    async fn timeout_is_timeout_uncertain_and_counts_as_a_failure() {
        let config = MemoryProvidersConfig {
            timeout_ms: 50,
            order: vec![ProviderKind::Hybrid],
            ..enabled()
        };
        let exec = executor(config);
        let slow = Fake::new("slow", ProviderKind::Hybrid, Behaviour::Slow(5_000));
        let started = std::time::Instant::now();
        let error = exec
            .execute(
                &[&slow],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(error.code(), "unavailable");
        assert_eq!(
            summary(error.attempts()),
            vec![(
                "slow".to_string(),
                AttemptStatus::Failed,
                Some("timeout_uncertain")
            )]
        );
        assert_eq!(exec.breakers().consecutive_failures("slow"), 1);
    }

    #[tokio::test]
    async fn cancellation_returns_promptly_and_is_not_a_failure() {
        let config = MemoryProvidersConfig {
            timeout_ms: 10_000,
            ..enabled()
        };
        let exec = executor(config);
        let slow = Fake::new("slow", ProviderKind::Hybrid, Behaviour::Slow(10_000));
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        let token = CancelToken::new();
        let canceller = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            canceller.cancel();
        });
        let started = std::time::Instant::now();
        let error = exec
            .execute(
                &[&slow, &lexical],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &token,
            )
            .await
            .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(error.code(), "timeout_uncertain");
        assert_eq!(
            summary(error.attempts()),
            vec![("slow".to_string(), AttemptStatus::Cancelled, None)]
        );
        assert_eq!(exec.breakers().consecutive_failures("slow"), 0);
        // Nothing after the cancelled call runs.
        assert_eq!(lexical.calls(), 0);

        // An already cancelled token calls nothing.
        let error = exec
            .execute(
                &[&lexical],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &token,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "timeout_uncertain");
        assert_eq!(lexical.calls(), 0);
    }

    #[tokio::test]
    async fn semaphore_exhaustion_is_timeout_uncertain_not_a_hang() {
        let config = MemoryProvidersConfig {
            timeout_ms: 50,
            max_concurrency: 1,
            order: vec![ProviderKind::Hybrid],
            ..enabled()
        };
        let exec = executor(config);
        let held = exec.semaphore.try_acquire().unwrap();
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);
        let started = std::time::Instant::now();
        let error = exec
            .execute(
                &[&hybrid],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(
            summary(error.attempts()),
            vec![(
                "hybrid".to_string(),
                AttemptStatus::Failed,
                Some("timeout_uncertain")
            )]
        );
        assert_eq!(hybrid.calls(), 0);
        // The executor's own limit does not count against the provider.
        assert_eq!(exec.breakers().consecutive_failures("hybrid"), 0);
        drop(held);

        let outcome = exec
            .execute(
                &[&hybrid],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert!(!outcome.degraded);
    }

    #[tokio::test]
    async fn first_preference_success_is_not_degraded() {
        let exec = executor(enabled());
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        let outcome = exec
            .execute(
                &[&lexical, &hybrid],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(outcome.result.provider.id, "hybrid");
        assert!(!outcome.degraded);
        assert!(!outcome.result.degraded);
        assert!(outcome.authoritative);
        assert_eq!(lexical.calls(), 0);
    }

    #[tokio::test]
    async fn degradation_order_is_deterministic_and_marks_degraded() {
        let exec = executor(enabled());
        let semantic = Fake::new("semantic", ProviderKind::Semantic, Behaviour::Answer);
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        let learned = Fake::new("learned", ProviderKind::Learned, Behaviour::Answer);
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Fail(internal()));
        let providers: [&dyn MemoryProvider; 4] = [&semantic, &lexical, &learned, &hybrid];

        let order: Vec<String> = exec
            .attempt_order(&providers)
            .iter()
            .map(|p| p.info().id)
            .collect();
        assert_eq!(order, vec!["hybrid".to_string(), "lexical".to_string()]);

        let mut runs = Vec::new();
        for _ in 0..2 {
            let outcome = exec
                .execute(
                    &providers,
                    &pool(),
                    &query(),
                    &resolved(),
                    &caller(),
                    &CancelToken::new(),
                )
                .await
                .unwrap();
            assert_eq!(outcome.result.provider.id, "lexical");
            assert!(outcome.degraded);
            assert!(outcome.result.degraded);
            assert!(outcome.authoritative);
            runs.push(summary(&outcome.attempts));
        }
        assert_eq!(runs[0], runs[1]);
        assert_eq!(
            runs[0],
            vec![
                (
                    "hybrid".to_string(),
                    AttemptStatus::Failed,
                    Some("internal")
                ),
                ("lexical".to_string(), AttemptStatus::Succeeded, None),
            ]
        );
        // Kinds outside the order are never called.
        assert_eq!(semantic.calls(), 0);
        assert_eq!(learned.calls(), 0);
    }

    #[tokio::test]
    async fn open_breaker_and_unavailable_providers_are_skipped_in_order() {
        let exec = executor(enabled());
        for _ in 0..3 {
            exec.breakers()
                .admit("hybrid", 10_000)
                .expect("closed")
                .failure(10_000);
        }
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);
        let mut lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        lexical.availability = Availability::Unavailable {
            reason: "fts missing".into(),
        };
        let error = exec
            .execute(
                &[&hybrid, &lexical],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "unavailable");
        assert_eq!(
            summary(error.attempts()),
            vec![
                (
                    "hybrid".to_string(),
                    AttemptStatus::Skipped,
                    Some("unavailable")
                ),
                (
                    "lexical".to_string(),
                    AttemptStatus::Skipped,
                    Some("unavailable")
                ),
            ]
        );
        assert_eq!(error.attempts()[0].detail.as_deref(), Some("circuit open"));
        assert_eq!(hybrid.calls(), 0);
        assert_eq!(lexical.calls(), 0);
        assert!(error.to_string().contains("hybrid unavailable"));
    }

    #[tokio::test]
    async fn learned_alone_is_never_authoritative() {
        let mut config = enabled();
        config.providers.learned = true;
        config.order = vec![
            ProviderKind::Hybrid,
            ProviderKind::Learned,
            ProviderKind::Lexical,
        ];
        let exec = executor(config);
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Fail(internal()));
        let learned = Fake::new("learned", ProviderKind::Learned, Behaviour::Answer);
        let failing_lexical = Fake::new(
            "lexical",
            ProviderKind::Lexical,
            Behaviour::Fail(ProviderError::Unavailable {
                reason: "down".into(),
            }),
        );
        let outcome = exec
            .execute(
                &[&hybrid, &learned, &failing_lexical],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(outcome.result.provider.kind, ProviderKind::Learned);
        assert!(!outcome.authoritative);
        assert!(outcome.degraded);
        assert!(outcome.result.degraded);
        assert!(outcome
            .result
            .claims
            .iter()
            .all(|claim| claim.status == ClaimStatus::Hypothesis));
        // The learned success did not stop the search for an authoritative answer.
        assert_eq!(failing_lexical.calls(), 1);

        // With an authoritative success after it, learned output is only advisory.
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        let outcome = exec
            .execute(
                &[&hybrid, &learned, &lexical],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(outcome.result.provider.id, "lexical");
        assert!(outcome.authoritative);
        assert!(outcome.degraded);
        assert_eq!(outcome.advisory.len(), 1);
        assert_eq!(
            outcome.advisory[0].claims[0].status,
            ClaimStatus::Hypothesis
        );
    }

    #[tokio::test]
    async fn learned_is_skipped_by_default_and_never_required() {
        let mut config = enabled();
        config.order = vec![ProviderKind::Learned, ProviderKind::Lexical];
        let exec = executor(config);
        let learned = Fake::new("learned", ProviderKind::Learned, Behaviour::Answer);
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        let outcome = exec
            .execute(
                &[&learned, &lexical],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(outcome.result.provider.id, "lexical");
        assert!(outcome.authoritative);
        assert_eq!(
            summary(&outcome.attempts)[0],
            (
                "learned".to_string(),
                AttemptStatus::Skipped,
                Some("disabled")
            )
        );
        assert_eq!(learned.calls(), 0);
    }

    #[tokio::test]
    async fn external_provider_is_prohibited_unless_the_machine_allows_it() {
        let mut remote = Fake::new("remote", ProviderKind::Hybrid, Behaviour::Answer);
        remote.external = true;
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);

        let exec = executor(enabled());
        let outcome = exec
            .execute(
                &[&remote, &lexical],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(
            summary(&outcome.attempts)[0],
            (
                "remote".to_string(),
                AttemptStatus::Skipped,
                Some("prohibited")
            )
        );
        assert_eq!(remote.calls(), 0);
        assert_eq!(outcome.result.provider.id, "lexical");

        let exec = executor(MemoryProvidersConfig {
            allow_external: true,
            ..enabled()
        });
        let outcome = exec
            .execute(
                &[&remote, &lexical],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(outcome.result.provider.id, "remote");
        assert_eq!(remote.calls(), 1);
    }

    #[tokio::test]
    async fn refuses_when_disabled_or_not_permitted() {
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);

        let exec = executor(MemoryProvidersConfig::default());
        let error = exec
            .execute(
                &[&hybrid],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "disabled");

        let exec = executor(enabled());
        let foreign = CallerScope {
            project_ids: vec!["other".into()],
            may_read_memory: true,
        };
        let error = exec
            .execute(
                &[&hybrid],
                &pool(),
                &query(),
                &resolved(),
                &foreign,
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "unauthorised");
        assert_eq!(hybrid.calls(), 0);
    }

    #[tokio::test]
    async fn breaker_opens_through_the_executor_and_probes_after_cooldown() {
        let clock = Arc::new(FakeClock(AtomicI64::new(0)));
        let config = MemoryProvidersConfig {
            order: vec![ProviderKind::Hybrid],
            ..enabled()
        };
        let exec = ProviderExecutor::with_clock(config, clock.clone());
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Fail(internal()));
        for _ in 0..3 {
            exec.execute(
                &[&hybrid],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        }
        assert_eq!(hybrid.calls(), 3);
        let error = exec
            .execute(
                &[&hybrid],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.attempts()[0].status, AttemptStatus::Skipped);
        assert_eq!(hybrid.calls(), 3);

        clock.0.store(1_000, Ordering::SeqCst);
        exec.execute(
            &[&hybrid],
            &pool(),
            &query(),
            &resolved(),
            &caller(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
        // One probe went through and failed: open again.
        assert_eq!(hybrid.calls(), 4);
        assert_eq!(
            exec.breakers().state("hybrid", 1_000),
            crate::provider::BreakerState::Open
        );
    }

    /// P02-R05-F01: dropping the `execute` future while the half-open probe
    /// is in flight gives the probe back, so the provider is admitted again.
    #[tokio::test]
    async fn dropped_execute_future_releases_the_half_open_probe() {
        use crate::provider::BreakerState;

        let clock = Arc::new(FakeClock(AtomicI64::new(0)));
        let config = MemoryProvidersConfig {
            timeout_ms: 10_000,
            order: vec![ProviderKind::Hybrid],
            breaker: crate::provider::BreakerSettings {
                failures: 1,
                cooldown_ms: 100,
            },
            ..enabled()
        };
        let exec = ProviderExecutor::with_clock(config, clock.clone());
        exec.breakers().admit("slow", 0).expect("closed").failure(0);
        assert_eq!(exec.breakers().state("slow", 0), BreakerState::Open);
        clock.0.store(100, Ordering::SeqCst);
        assert_eq!(exec.breakers().state("slow", 100), BreakerState::HalfOpen);

        let slow = Fake::new("slow", ProviderKind::Hybrid, Behaviour::Slow(10_000));
        let token = CancelToken::new();
        let dropped = tokio::time::timeout(
            Duration::from_millis(50),
            exec.execute(&[&slow], &pool(), &query(), &resolved(), &caller(), &token),
        )
        .await;
        assert!(
            dropped.is_err(),
            "the probe call should still have been running"
        );
        assert_eq!(slow.calls(), 1);

        // The probe was given back, not counted: half-open, and admitted again.
        assert_eq!(exec.breakers().state("slow", 100), BreakerState::HalfOpen);
        assert_eq!(exec.breakers().consecutive_failures("slow"), 1);
        let probe = exec
            .breakers()
            .admit("slow", 100)
            .expect("admitted again after the dropped probe");
        assert!(probe.is_probe());
        probe.release();

        // Through the executor too: the next probe answers and closes it.
        let fast = Fake::new("slow", ProviderKind::Hybrid, Behaviour::Answer);
        let outcome = exec
            .execute(
                &[&fast],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(outcome.result.provider.id, "slow");
        assert_eq!(fast.calls(), 1);
        assert_eq!(exec.breakers().state("slow", 100), BreakerState::Closed);
    }

    /// P02-R05-F09: configurations built in code with out-of-range values
    /// neither panic nor escape the loader's limits.
    #[tokio::test]
    async fn out_of_range_in_code_configs_are_clamped() {
        let exec = executor(MemoryProvidersConfig {
            timeout_ms: u64::MAX,
            max_concurrency: usize::MAX,
            order: vec![ProviderKind::Hybrid],
            ..enabled()
        });
        assert_eq!(exec.semaphore.available_permits(), MAX_CONCURRENCY);
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);
        let outcome = exec
            .execute(
                &[&hybrid],
                &pool(),
                &query(),
                &resolved(),
                &caller(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert!(outcome.authoritative);
        assert!(!outcome.degraded);

        let exec = executor(MemoryProvidersConfig {
            max_concurrency: 0,
            ..enabled()
        });
        assert_eq!(exec.semaphore.available_permits(), 1);

        let now = Instant::now();
        let deadline = deadline_after(u64::MAX);
        assert!(deadline >= now);
        assert!(deadline <= Instant::now() + Duration::from_millis(MAX_TIMEOUT_MS));
        assert!(deadline_after(50) <= Instant::now() + Duration::from_millis(50));
    }

    /// P02-R05-F02: the executor refuses a query whose project claim
    /// disagrees with the resolved project before any provider runs.
    #[tokio::test]
    async fn mismatching_project_claim_is_refused_as_invalid() {
        let exec = executor(enabled());
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);
        let other = ResolvedProject {
            replication_id: Some("other".into()),
            canonical_root: "/work/other".into(),
        };
        let everything = CallerScope {
            project_ids: vec!["proj".into(), "other".into()],
            may_read_memory: true,
        };
        let error = exec
            .execute(
                &[&hybrid],
                &pool(),
                &query(),
                &other,
                &everything,
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "invalid");
        assert!(error.attempts().is_empty());
        assert_eq!(hybrid.calls(), 0);
    }

    /// The ADR-002 taxonomy, copied here because this crate cannot depend on
    /// `ax-remote-client`. `ax-mcp` checks the copy against `ErrorCode`.
    const ADR_002_CODES: [&str; 10] = [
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

    /// One of each variant. The `match` has no wildcard, so a new variant
    /// fails to compile here until it is listed.
    fn every_provider_error() -> Vec<ProviderError> {
        let all = vec![
            ProviderError::Unsupported { reason: "r".into() },
            ProviderError::Disabled { reason: "r".into() },
            ProviderError::Unavailable { reason: "r".into() },
            ProviderError::Unauthenticated { reason: "r".into() },
            ProviderError::Unauthorised { reason: "r".into() },
            ProviderError::Prohibited { reason: "r".into() },
            ProviderError::Invalid { reason: "r".into() },
            ProviderError::Conflict { reason: "r".into() },
            ProviderError::TimeoutUncertain { reason: "r".into() },
            internal(),
        ];
        for error in &all {
            match error {
                ProviderError::Unsupported { .. }
                | ProviderError::Disabled { .. }
                | ProviderError::Unavailable { .. }
                | ProviderError::Unauthenticated { .. }
                | ProviderError::Unauthorised { .. }
                | ProviderError::Prohibited { .. }
                | ProviderError::Invalid { .. }
                | ProviderError::Conflict { .. }
                | ProviderError::TimeoutUncertain { .. }
                | ProviderError::Internal { .. } => {}
            }
        }
        all
    }

    #[test]
    fn provider_codes_are_exactly_the_adr_002_taxonomy() {
        assert_eq!(ProviderError::CODES, ADR_002_CODES);
        let emitted: Vec<&str> = every_provider_error().iter().map(|e| e.code()).collect();
        assert_eq!(emitted, ADR_002_CODES.to_vec());
    }

    #[test]
    fn execute_error_codes_are_in_the_adr_002_taxonomy() {
        let mut errors: Vec<ExecuteError> = every_provider_error()
            .into_iter()
            .map(ExecuteError::Refused)
            .collect();
        errors.push(ExecuteError::Cancelled {
            attempts: Vec::new(),
        });
        errors.push(ExecuteError::Exhausted {
            attempts: Vec::new(),
        });
        for error in &errors {
            assert!(
                ADR_002_CODES.contains(&error.code()),
                "{} is not an ADR-002 code",
                error.code()
            );
            assert!(error.to_string().starts_with(error.code()), "{error}");
        }
        // P02-F001: a caller cancellation is `timeout_uncertain`, never `cancelled`.
        assert_eq!(
            ExecuteError::Cancelled {
                attempts: Vec::new()
            }
            .code(),
            "timeout_uncertain"
        );
    }

    /// Drives every skip reason and every failure code through `execute` and
    /// checks each recorded attempt code against the taxonomy.
    #[tokio::test]
    async fn every_attempt_code_is_in_the_adr_002_taxonomy() {
        let config = MemoryProvidersConfig {
            order: ProviderKind::ALL.to_vec(),
            breaker: crate::provider::BreakerSettings {
                failures: 1,
                cooldown_ms: 3_600_000,
            },
            ..enabled()
        };
        let exec = executor(config);
        // Learned is switched off by default: skipped as `disabled`.
        let learned = Fake::new("learned", ProviderKind::Learned, Behaviour::Answer);
        let mut external = Fake::new("external", ProviderKind::Hybrid, Behaviour::Answer);
        external.external = true;
        let mut off = Fake::new("off", ProviderKind::Hybrid, Behaviour::Answer);
        off.availability = Availability::Disabled;
        let mut missing = Fake::new("missing", ProviderKind::Hybrid, Behaviour::Answer);
        missing.availability = Availability::Unavailable {
            reason: "gone".into(),
        };
        let mut stub = Fake::new("stub", ProviderKind::Hybrid, Behaviour::Answer);
        stub.availability = Availability::Unimplemented;
        let failing: Vec<Fake> = every_provider_error()
            .into_iter()
            .enumerate()
            .map(|(n, error)| {
                let id: &'static str = Box::leak(format!("fail-{n}").into_boxed_str());
                Fake::new(id, ProviderKind::Lexical, Behaviour::Fail(error))
            })
            .collect();
        let mut providers: Vec<&dyn MemoryProvider> = vec![
            &learned as &dyn MemoryProvider,
            &external as &dyn MemoryProvider,
            &off as &dyn MemoryProvider,
            &missing as &dyn MemoryProvider,
            &stub as &dyn MemoryProvider,
        ];
        providers.extend(failing.iter().map(|fake| fake as &dyn MemoryProvider));

        let mut codes: Vec<&'static str> = Vec::new();
        for _ in 0..2 {
            // The second run finds the breakers of the counted failures open.
            let error = exec
                .execute(
                    &providers,
                    &pool(),
                    &query(),
                    &resolved(),
                    &caller(),
                    &CancelToken::new(),
                )
                .await
                .unwrap_err();
            codes.push(error.code());
            codes.extend(error.attempts().iter().filter_map(|a| a.code));
        }
        for code in &codes {
            assert!(
                ADR_002_CODES.contains(code),
                "{code} is not an ADR-002 code"
            );
        }
        for expected in ["disabled", "prohibited", "unavailable", "unsupported"] {
            assert!(codes.contains(&expected), "{expected} was not exercised");
        }
        assert_eq!(
            exec.breakers().state("fail-9", 10_000),
            crate::provider::BreakerState::Open
        );
    }
}

//! P02.H (AX-SPEC-INTELLIGENCE-001, round P02-R04): the memory provider layer
//! through its public API, on real project databases.
//!
//! - Contract: every built-in provider honours the result metadata.
//! - Isolation: a caller scoped to one project never reaches another.
//! - Fallback: an unavailable provider leaves ordinary retrieval intact.
//! - Compatibility: with the layer off (the default) nothing changes, and the
//!   hybrid provider answers exactly what public recall answers.
//!
//! Every error and attempt code is checked against the ADR-002 taxonomy.

use std::collections::HashSet;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;

use ax_memory::provider::{
    load_config, Attempt, AttemptStatus, Availability, BoxFuture, BreakerSettings, BreakerState,
    CallerScope, CancelToken, Claim, ClaimStatus, Clock, EvidenceSource, ExecuteError, Freshness,
    HybridProvider, LearnedProvider, LexicalProvider, MemoryProvider, MemoryProvidersConfig,
    ProjectRef, ProviderError, ProviderExecutor, ProviderInfo, ProviderItem, ProviderKind,
    ProviderQuery, ProviderResult, QueryPurpose, RecallScope, ResolvedProject, SemanticProvider,
    StructuralProvider, PROVIDER_SCHEMA_VERSION, PROVIDER_VERSION,
};
use ax_memory::{remember, search, Depth, RememberInput, SearchRequest};
use sqlx::SqlitePool;

/// The ADR-002 taxonomy, copied because ax-memory cannot depend on
/// `ax-remote-client`; `ax-mcp` checks the copy against `ErrorCode`.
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

const SHARED_FILE: &str = "crates/db/src/lib.rs";

async fn open_db(dir: &std::path::Path) -> ax_db::Database {
    ax_db::Database::open(&dir.join("ax.db")).await.unwrap()
}

fn note(title: String, body: &str, files: Vec<String>) -> RememberInput {
    RememberInput {
        title,
        body: body.into(),
        kind: Some("decision".into()),
        tags: vec![],
        files,
        source: Some("test".into()),
    }
}

/// Six memories that all mention "retry" and "lock" (so limits bite) and two
/// that do not. Titles carry `tag`, so two projects never share a row.
async fn seed(pool: &SqlitePool, tag: &str) -> Vec<String> {
    let rows = [
        (
            "Retry locked database writes",
            "Wrap every write in retry_locked so a busy lock does not fail the turn.",
            vec![SHARED_FILE.to_string()],
        ),
        (
            "Lock order for the vault",
            "Take the vault lock before the index lock to avoid a retry storm.",
            vec![SHARED_FILE.to_string()],
        ),
        (
            "Retry budget for sync",
            "Sync retries three times, then reports the lock holder.",
            vec!["crates/sync/src/lib.rs".to_string()],
        ),
        (
            "Retry backoff for the lock file",
            "Back off exponentially when the lock file is held; retry at most five times.",
            vec![
                SHARED_FILE.to_string(),
                "crates/sync/src/lib.rs".to_string(),
            ],
        ),
        (
            "Lock timeout in tests",
            "Tests retry the lock for one second before failing.",
            vec![],
        ),
        (
            "Retry the index lock after a crash",
            "A stale index lock is removed and the write is retried once.",
            vec!["crates/index/src/lib.rs".to_string()],
        ),
        (
            "Unrelated note about colours",
            "The theme uses tokens for every colour.",
            vec![],
        ),
        (
            "Unrelated note about fonts",
            "Headings use the display face.",
            vec![],
        ),
    ];
    let mut ids = Vec::new();
    for (title, body, files) in rows {
        let row = remember(pool, note(format!("{title} {tag}"), body, files))
            .await
            .unwrap();
        ids.push(row.id);
    }
    ids
}

/// Every built-in provider, in kind order.
fn builtins(scope: RecallScope) -> Vec<Box<dyn MemoryProvider>> {
    vec![
        Box::new(LexicalProvider::new(scope)),
        Box::new(SemanticProvider::new(scope)),
        Box::new(StructuralProvider::new(scope)),
        Box::new(HybridProvider::new(scope)),
        Box::new(LearnedProvider::new()),
    ]
}

fn assert_taxonomy(code: &str) {
    assert!(
        ADR_002_CODES.contains(&code),
        "{code} is not an ADR-002 code"
    );
}

fn assert_attempt_codes(attempts: &[Attempt]) {
    for attempt in attempts {
        if let Some(code) = attempt.code {
            assert_taxonomy(code);
        }
    }
}

fn summary(attempts: &[Attempt]) -> Vec<(String, AttemptStatus, Option<&'static str>)> {
    attempts
        .iter()
        .map(|a| (a.provider_id.clone(), a.status, a.code))
        .collect()
}

fn ids_of(result: &ProviderResult) -> Vec<String> {
    result.items.iter().map(|i| i.memory_id.clone()).collect()
}

/// A provider with a scripted answer: an error, or one item plus a claim
/// that wrongly claims to be verified (the executor must not pass that on).
struct Fake {
    id: &'static str,
    kind: ProviderKind,
    error: Option<ProviderError>,
    calls: AtomicUsize,
}

impl Fake {
    fn failing(id: &'static str, kind: ProviderKind, error: ProviderError) -> Self {
        Self {
            id,
            kind,
            error: Some(error),
            calls: AtomicUsize::new(0),
        }
    }

    fn answering(id: &'static str, kind: ProviderKind) -> Self {
        Self {
            id,
            kind,
            error: None,
            calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl MemoryProvider for Fake {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: self.id.into(),
            kind: self.kind,
            version: PROVIDER_VERSION.into(),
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
        self.calls.fetch_add(1, Ordering::SeqCst);
        let answer = match &self.error {
            Some(error) => Err(error.clone()),
            None => {
                let mut claim = Claim::hypothesis("a learned statement", Vec::new());
                claim.status = ClaimStatus::Verified;
                Ok(ProviderResult {
                    schema_version: PROVIDER_SCHEMA_VERSION,
                    provider: self.info(),
                    availability: Availability::Available,
                    items: vec![ProviderItem {
                        memory_id: format!("{}-1", self.id),
                        score: 1.0,
                        rank: 0,
                        evidence: Vec::new(),
                    }],
                    claims: vec![claim],
                    degraded: false,
                    elapsed_ms: 0,
                })
            }
        };
        Box::pin(std::future::ready(answer))
    }
}

/// Counts calls to a real provider.
struct Counting<P> {
    inner: P,
    calls: AtomicUsize,
}

impl<P> Counting<P> {
    fn new(inner: P) -> Self {
        Self {
            inner,
            calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl<P: MemoryProvider> MemoryProvider for Counting<P> {
    fn info(&self) -> ProviderInfo {
        self.inner.info()
    }

    fn availability(&self) -> Availability {
        self.inner.availability()
    }

    fn retrieve<'a>(
        &'a self,
        pool: &'a SqlitePool,
        query: &'a ProviderQuery,
    ) -> BoxFuture<'a, Result<ProviderResult, ProviderError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.retrieve(pool, query)
    }
}

/// Time that only moves when a test moves it.
struct FixedClock(AtomicI64);

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn project(id: &str, root: &std::path::Path) -> ProjectRef {
    ProjectRef {
        id: Some(id.into()),
        root_alias: Some(root.display().to_string()),
    }
}

/// What the server resolves for the project `project(id, root)` claims.
fn resolved(id: &str, root: &std::path::Path) -> ResolvedProject {
    ResolvedProject {
        replication_id: Some(id.into()),
        canonical_root: root.display().to_string(),
    }
}

fn caller_for(keys: &[&str]) -> CallerScope {
    CallerScope {
        project_ids: keys.iter().map(|k| k.to_string()).collect(),
        may_read_memory: true,
    }
}

fn enabled() -> MemoryProvidersConfig {
    MemoryProvidersConfig {
        enabled: true,
        ..MemoryProvidersConfig::default()
    }
}

fn fixed_executor(config: MemoryProvidersConfig) -> (ProviderExecutor, Arc<FixedClock>) {
    let clock = Arc::new(FixedClock(AtomicI64::new(1_000_000)));
    (ProviderExecutor::with_clock(config, clock.clone()), clock)
}

// ---------------------------------------------------------------------------
// (a) Contract
// ---------------------------------------------------------------------------

/// Limit, rank order, identity, elapsed time and hypothesis-only claims, for
/// every built-in provider, limit, purpose and scope. Ranks are zero-based
/// (`ProviderItem::rank` is "zero-based position in this result"), so a
/// result of n items carries ranks 0..n in order.
#[tokio::test]
async fn every_builtin_provider_honours_the_result_contract() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    let seeded: HashSet<String> = seed(db.pool(), "alpha").await.into_iter().collect();

    for scope in [RecallScope::Injectable, RecallScope::All] {
        for purpose in [QueryPurpose::Recall, QueryPurpose::Preflight] {
            for limit in [1usize, 2, 3, 10] {
                let query = ProviderQuery {
                    purpose,
                    files: vec![SHARED_FILE.to_string()],
                    ..ProviderQuery::new("retry lock", limit)
                };
                for provider in builtins(scope) {
                    let info = provider.info();
                    let context = format!("{} {scope:?} {purpose:?} limit {limit}", info.id);
                    assert_eq!(info.version, PROVIDER_VERSION, "{context}");
                    assert_eq!(info.id, info.kind.as_str(), "{context}");
                    assert!(!info.external, "{context}");
                    let answer = provider.retrieve(db.pool(), &query).await;
                    if info.kind == ProviderKind::Learned {
                        // Not implemented: a refusal, never a panic or a row.
                        let error = answer.unwrap_err();
                        assert_eq!(error.code(), "unsupported", "{context}");
                        assert_taxonomy(error.code());
                        continue;
                    }
                    let result = answer.unwrap_or_else(|e| panic!("{context}: {e}"));
                    assert_eq!(result.schema_version, PROVIDER_SCHEMA_VERSION, "{context}");
                    assert_eq!(result.provider, info, "{context}");
                    assert_eq!(result.availability, Availability::Available, "{context}");
                    assert!(result.items.len() <= limit, "{context}");
                    // Set from a real clock; a tiny local DB stays far below a minute.
                    assert!(result.elapsed_ms < 60_000, "{context}");
                    let ranks: Vec<usize> = result.items.iter().map(|i| i.rank).collect();
                    let expected: Vec<usize> = (0..result.items.len()).collect();
                    assert_eq!(ranks, expected, "{context}");
                    let mut unique = HashSet::new();
                    for item in &result.items {
                        assert!(
                            unique.insert(item.memory_id.clone()),
                            "{context}: duplicate"
                        );
                        assert!(seeded.contains(&item.memory_id), "{context}");
                        assert!(item.score.is_finite(), "{context}");
                        assert_eq!(item.evidence[0].source, EvidenceSource::MemoryRow);
                        assert_eq!(item.evidence[0].reference, item.memory_id);
                    }
                    if info.kind != ProviderKind::Hybrid {
                        // Hybrid keeps recall's own order (checked against
                        // recall in memory_provider.rs); the others rank by score.
                        for pair in result.items.windows(2) {
                            assert!(pair[0].score >= pair[1].score, "{context}: score order");
                        }
                    }
                    assert!(
                        result
                            .claims
                            .iter()
                            .all(|claim| claim.status != ClaimStatus::Verified),
                        "{context}: a provider returned a verified claim"
                    );
                    if info.kind == ProviderKind::Lexical {
                        // Six seeded rows match "retry" or "lock": the limit bites.
                        assert_eq!(result.items.len(), limit.min(6), "{context}");
                    }
                }
            }
        }
    }
}

/// Point-in-time retrieval is refused with a taxonomy code, at either depth
/// and for any timestamp, and never panics.
#[tokio::test]
async fn as_of_freshness_is_a_provider_error_for_every_provider() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    for as_of in [i64::MIN, -1, 0, 1, i64::MAX] {
        for include_archive in [false, true] {
            let query = ProviderQuery {
                freshness: Freshness {
                    as_of_ms: Some(as_of),
                    include_archive,
                },
                files: vec![SHARED_FILE.to_string()],
                ..ProviderQuery::new("retry lock", 5)
            };
            for provider in builtins(RecallScope::All) {
                let error = provider
                    .retrieve(db.pool(), &query)
                    .await
                    .expect_err("asOfMs must be refused");
                assert_eq!(
                    error.code(),
                    "unsupported",
                    "{} asOf {as_of} archive {include_archive}",
                    provider.info().id
                );
                assert_taxonomy(error.code());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// (b) Isolation
// ---------------------------------------------------------------------------

/// A caller scoped to project A is refused project B's activation key, also
/// when it names B's path (B has a replication id, ADR-008) or omits B's id
/// from its claim, and a claim that disagrees with the server-resolved
/// project is `invalid`; no provider runs. Its own project answers from A's
/// rows only.
#[tokio::test]
async fn a_caller_scoped_to_one_project_never_reaches_another() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let db_a = open_db(dir_a.path()).await;
    let db_b = open_db(dir_b.path()).await;
    let ids_a: HashSet<String> = seed(db_a.pool(), "alpha").await.into_iter().collect();
    let ids_b: HashSet<String> = seed(db_b.pool(), "beta").await.into_iter().collect();
    assert!(ids_a.is_disjoint(&ids_b));

    let project_a = project("proj-a", dir_a.path());
    let project_b = project("proj-b", dir_b.path());
    let b_path = dir_b.path().display().to_string();
    let resolved_b = resolved("proj-b", dir_b.path());

    let (exec, _clock) = fixed_executor(enabled());
    let hybrid = Counting::new(HybridProvider::default());
    let lexical = Counting::new(LexicalProvider::default());
    let providers: [&dyn MemoryProvider; 2] = [&hybrid, &lexical];

    let query_b = ProviderQuery {
        project: project_b.clone(),
        ..ProviderQuery::new("retry lock alpha beta", 10)
    };
    for caller in [
        caller_for(&["proj-a"]),
        caller_for(&["proj-a", b_path.as_str()]),
        CallerScope {
            project_ids: vec!["proj-b".into()],
            may_read_memory: false,
        },
    ] {
        let error = exec
            .execute(
                &providers,
                db_b.pool(),
                &query_b,
                &resolved_b,
                &caller,
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "unauthorised", "{caller:?}");
        assert!(matches!(
            error,
            ExecuteError::Refused(ProviderError::Unauthorised { .. })
        ));
        assert!(error.attempts().is_empty());
    }

    // P02-R05-F02: omitting the id from the claim does not fall back to the
    // path; B is keyed by its replication id, which the server resolved.
    let alias_only_b = ProviderQuery {
        project: ProjectRef {
            id: None,
            root_alias: Some(b_path.clone()),
        },
        ..ProviderQuery::new("retry lock alpha beta", 10)
    };
    let error = exec
        .execute(
            &providers,
            db_b.pool(),
            &alias_only_b,
            &resolved_b,
            &caller_for(&["proj-a", b_path.as_str()]),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "unauthorised");

    // A claim for A while the server serves B is refused as invalid, even
    // for a caller scoped to both.
    let claims_a = ProviderQuery {
        project: project_a.clone(),
        ..ProviderQuery::new("retry lock alpha beta", 10)
    };
    let error = exec
        .execute(
            &providers,
            db_b.pool(),
            &claims_a,
            &resolved_b,
            &caller_for(&["proj-a", "proj-b"]),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "invalid");
    assert!(matches!(
        error,
        ExecuteError::Refused(ProviderError::Invalid { .. })
    ));
    assert_eq!(hybrid.calls(), 0);
    assert_eq!(lexical.calls(), 0);

    // The same caller on its own project is answered from A's rows only.
    let query_a = ProviderQuery {
        project: project_a,
        files: vec![SHARED_FILE.to_string()],
        ..ProviderQuery::new("retry lock alpha beta", 10)
    };
    let outcome = exec
        .execute(
            &providers,
            db_a.pool(),
            &query_a,
            &resolved("proj-a", dir_a.path()),
            &caller_for(&["proj-a"]),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert!(outcome.authoritative);
    assert!(!outcome.result.items.is_empty());
    for id in ids_of(&outcome.result) {
        assert!(ids_a.contains(&id) && !ids_b.contains(&id), "{id}");
    }

    // Every provider on A's pool, in both scopes, sees only A's rows.
    for scope in [RecallScope::Injectable, RecallScope::All] {
        for provider in builtins(scope) {
            if provider.info().kind == ProviderKind::Learned {
                continue;
            }
            let result = provider.retrieve(db_a.pool(), &query_a).await.unwrap();
            for id in ids_of(&result) {
                assert!(
                    ids_a.contains(&id) && !ids_b.contains(&id),
                    "{} {scope:?} returned {id} outside project A",
                    provider.info().id
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// (c) Fallback
// ---------------------------------------------------------------------------

fn unavailable() -> ProviderError {
    ProviderError::Unavailable {
        reason: "hybrid backend is down".into(),
    }
}

fn project_query(dir: &std::path::Path) -> ProviderQuery {
    ProviderQuery {
        project: project("proj-a", dir),
        ..ProviderQuery::new("retry lock", 5)
    }
}

/// An unavailable first preference falls back to the real lexical provider:
/// the answer is lexical's own, marked degraded, with the attempts in order.
#[tokio::test]
async fn unavailable_hybrid_falls_back_to_lexical_and_is_degraded() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let query = project_query(dir.path());

    let (exec, _clock) = fixed_executor(enabled());
    assert_eq!(
        exec.config().order,
        vec![ProviderKind::Hybrid, ProviderKind::Lexical]
    );
    let hybrid = Fake::failing("hybrid", ProviderKind::Hybrid, unavailable());
    let lexical = LexicalProvider::default();
    let providers: [&dyn MemoryProvider; 2] = [&hybrid, &lexical];
    let outcome = exec
        .execute(
            &providers,
            db.pool(),
            &query,
            &resolved("proj-a", dir.path()),
            &caller_for(&["proj-a"]),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(outcome.result.provider.id, "lexical");
    assert!(outcome.degraded);
    assert!(outcome.result.degraded);
    assert!(outcome.authoritative);
    assert!(outcome.advisory.is_empty());
    assert_eq!(
        summary(&outcome.attempts),
        vec![
            (
                "hybrid".to_string(),
                AttemptStatus::Failed,
                Some("unavailable")
            ),
            ("lexical".to_string(), AttemptStatus::Succeeded, None),
        ]
    );
    assert_attempt_codes(&outcome.attempts);
    assert_eq!(hybrid.calls(), 1);

    // Ordinary retrieval is intact: the fallback answer is lexical's own.
    let direct = lexical.retrieve(db.pool(), &query).await.unwrap();
    assert!(!direct.items.is_empty());
    assert_eq!(ids_of(&outcome.result), ids_of(&direct));
}

/// When every provider fails, the error is `Exhausted` with every attempt,
/// in order, and a taxonomy code.
#[tokio::test]
async fn all_failing_providers_are_exhausted_with_every_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    let query = project_query(dir.path());

    let (exec, _clock) = fixed_executor(enabled());
    let hybrid = Fake::failing("hybrid", ProviderKind::Hybrid, unavailable());
    let lexical = Fake::failing(
        "lexical",
        ProviderKind::Lexical,
        ProviderError::Internal {
            message: "fts query failed".into(),
        },
    );
    let providers: [&dyn MemoryProvider; 2] = [&hybrid, &lexical];
    let error = exec
        .execute(
            &providers,
            db.pool(),
            &query,
            &resolved("proj-a", dir.path()),
            &caller_for(&["proj-a"]),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    let ExecuteError::Exhausted { attempts } = &error else {
        panic!("expected Exhausted, got {error:?}");
    };
    assert_eq!(
        summary(attempts),
        vec![
            (
                "hybrid".to_string(),
                AttemptStatus::Failed,
                Some("unavailable")
            ),
            (
                "lexical".to_string(),
                AttemptStatus::Failed,
                Some("internal")
            ),
        ]
    );
    assert_attempt_codes(attempts);
    assert_eq!(error.code(), "unavailable");
    assert_taxonomy(error.code());
    assert_eq!(hybrid.calls(), 1);
    assert_eq!(lexical.calls(), 1);
}

/// After `breaker.failures` failures the breaker opens; the provider is then
/// skipped (not called) with `unavailable` / "circuit open", and the
/// fallback keeps answering.
#[tokio::test]
async fn breaker_opens_after_failures_and_the_provider_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let query = project_query(dir.path());

    let config = MemoryProvidersConfig {
        breaker: BreakerSettings {
            failures: 2,
            cooldown_ms: 3_600_000,
        },
        ..enabled()
    };
    let (exec, clock) = fixed_executor(config);
    let hybrid = Fake::failing("hybrid", ProviderKind::Hybrid, unavailable());
    let lexical = LexicalProvider::default();
    let providers: [&dyn MemoryProvider; 2] = [&hybrid, &lexical];
    let caller = caller_for(&["proj-a"]);

    for run in 1..=2 {
        let outcome = exec
            .execute(
                &providers,
                db.pool(),
                &query,
                &resolved("proj-a", dir.path()),
                &caller,
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(outcome.result.provider.id, "lexical");
        assert_eq!(outcome.attempts[0].status, AttemptStatus::Failed);
        assert_eq!(hybrid.calls(), run);
    }
    let now = clock.now_ms();
    assert_eq!(exec.breakers().state("hybrid", now), BreakerState::Open);

    let outcome = exec
        .execute(
            &providers,
            db.pool(),
            &query,
            &resolved("proj-a", dir.path()),
            &caller,
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(hybrid.calls(), 2, "an open breaker sends no call");
    assert_eq!(
        summary(&outcome.attempts),
        vec![
            (
                "hybrid".to_string(),
                AttemptStatus::Skipped,
                Some("unavailable")
            ),
            ("lexical".to_string(), AttemptStatus::Succeeded, None),
        ]
    );
    assert_eq!(outcome.attempts[0].detail.as_deref(), Some("circuit open"));
    assert_attempt_codes(&outcome.attempts);
    assert_eq!(outcome.result.provider.id, "lexical");
    assert!(outcome.degraded);
}

/// A success from the learned provider alone is never authoritative and its
/// claims are hypotheses; the real (unimplemented) learned provider is
/// skipped and never required.
#[tokio::test]
async fn learned_only_success_is_not_authoritative() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let query = project_query(dir.path());
    let caller = caller_for(&["proj-a"]);

    let mut config = enabled();
    config.providers.learned = true;
    config.order = vec![ProviderKind::Learned, ProviderKind::Hybrid];
    let (exec, _clock) = fixed_executor(config);

    let learned = Fake::answering("learned", ProviderKind::Learned);
    let hybrid = Fake::failing("hybrid", ProviderKind::Hybrid, unavailable());
    let providers: [&dyn MemoryProvider; 2] = [&learned, &hybrid];
    let outcome = exec
        .execute(
            &providers,
            db.pool(),
            &query,
            &resolved("proj-a", dir.path()),
            &caller,
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(outcome.result.provider.kind, ProviderKind::Learned);
    assert!(!outcome.authoritative);
    assert!(outcome.degraded);
    assert!(outcome.result.degraded);
    assert!(!outcome.result.claims.is_empty());
    assert!(outcome
        .result
        .claims
        .iter()
        .all(|claim| claim.status == ClaimStatus::Hypothesis));
    assert_attempt_codes(&outcome.attempts);
    assert_eq!(
        hybrid.calls(),
        1,
        "learned success does not stop the search"
    );

    // The real learned provider is unimplemented: skipped, hybrid answers.
    let real_learned = LearnedProvider::new();
    let real_hybrid = HybridProvider::default();
    let providers: [&dyn MemoryProvider; 2] = [&real_learned, &real_hybrid];
    let outcome = exec
        .execute(
            &providers,
            db.pool(),
            &query,
            &resolved("proj-a", dir.path()),
            &caller,
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert!(outcome.authoritative);
    assert_eq!(outcome.result.provider.id, "hybrid");
    assert_eq!(
        summary(&outcome.attempts)[0],
        (
            "learned".to_string(),
            AttemptStatus::Skipped,
            Some("unsupported")
        )
    );
    assert_attempt_codes(&outcome.attempts);
}

// ---------------------------------------------------------------------------
// (d) Backwards compatibility
// ---------------------------------------------------------------------------

/// With no configuration (or configuration without `memoryProviders`) the
/// layer is off; the executor refuses with `disabled` before any provider
/// runs, and public recall answers the same before and after.
#[tokio::test]
async fn the_layer_is_off_by_default_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    let missing_machine = dir.path().join("no-such-config.json");

    let loaded = load_config(None, &root);
    assert!(!loaded.config.enabled);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    let loaded = load_config(Some(missing_machine.as_path()), &root);
    assert!(!loaded.config.enabled);
    assert_eq!(loaded.config, MemoryProvidersConfig::default());

    // Files that exist but do not mention the key keep the layer off.
    let machine = dir.path().join("config.json");
    std::fs::write(&machine, r#"{ "other": { "enabled": true } }"#).unwrap();
    std::fs::write(root.join("ax.json"), r#"{ "name": "app" }"#).unwrap();
    let loaded = load_config(Some(machine.as_path()), &root);
    assert!(!loaded.config.enabled);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    for kind in ProviderKind::ALL {
        assert!(!loaded.config.kind_enabled(kind), "{kind:?}");
    }

    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let request = SearchRequest {
        query: "retry lock".into(),
        depth: Depth::Hot,
        files: vec![SHARED_FILE.to_string()],
        limit: 5,
        ..SearchRequest::default()
    };
    let before: Vec<(String, f64)> = search(db.pool(), &request)
        .await
        .unwrap()
        .into_iter()
        .map(|m| (m.memory.id, m.score))
        .collect();

    let exec = ProviderExecutor::new(loaded.config);
    let hybrid = Counting::new(HybridProvider::default());
    let providers: [&dyn MemoryProvider; 1] = [&hybrid];
    let error = exec
        .execute(
            &providers,
            db.pool(),
            &project_query(dir.path()),
            &resolved("proj-a", dir.path()),
            &caller_for(&["proj-a"]),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "disabled");
    assert!(matches!(
        error,
        ExecuteError::Refused(ProviderError::Disabled { .. })
    ));
    assert!(error.attempts().is_empty());
    assert_eq!(hybrid.calls(), 0);

    let after: Vec<(String, f64)> = search(db.pool(), &request)
        .await
        .unwrap()
        .into_iter()
        .map(|m| (m.memory.id, m.score))
        .collect();
    assert_eq!(after, before);
}

/// Enabled, with hybrid first, the executor's answer is exactly public hot
/// recall (`search(Depth::Hot)`): same ids, order and scores, not degraded.
/// The provider-level equivalence lives in `memory_provider.rs`.
#[tokio::test]
async fn executor_hybrid_answer_equals_hot_search() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let (exec, _clock) = fixed_executor(enabled());
    let hybrid = HybridProvider::new(RecallScope::Injectable);
    let lexical = LexicalProvider::new(RecallScope::Injectable);
    let providers: [&dyn MemoryProvider; 2] = [&hybrid, &lexical];

    for files in [vec![], vec![SHARED_FILE.to_string()]] {
        for text in ["retry lock", "vault lock order", "nothing matches zzqx"] {
            let expected: Vec<(String, f64)> = search(
                db.pool(),
                &SearchRequest {
                    query: text.into(),
                    depth: Depth::Hot,
                    files: files.clone(),
                    limit: 5,
                    ..SearchRequest::default()
                },
            )
            .await
            .unwrap()
            .into_iter()
            .map(|m| (m.memory.id, m.score))
            .collect();
            let query = ProviderQuery {
                project: project("proj-a", dir.path()),
                files: files.clone(),
                ..ProviderQuery::new(text, 5)
            };
            let outcome = exec
                .execute(
                    &providers,
                    db.pool(),
                    &query,
                    &resolved("proj-a", dir.path()),
                    &caller_for(&["proj-a"]),
                    &CancelToken::new(),
                )
                .await
                .unwrap();
            assert_eq!(outcome.result.provider.id, "hybrid", "{text:?}");
            assert!(!outcome.degraded, "{text:?}");
            assert!(outcome.authoritative, "{text:?}");
            let got: Vec<(String, f64)> = outcome
                .result
                .items
                .into_iter()
                .map(|i| (i.memory_id, i.score))
                .collect();
            assert_eq!(got, expected, "{text:?} files {files:?}");
        }
    }
}

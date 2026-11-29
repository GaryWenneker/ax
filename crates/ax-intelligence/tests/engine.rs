//! The whole path of one request, with mock providers only: no socket is opened.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use ax_intelligence::budget::{BudgetLimit, Ledger, Period, Price};
use ax_intelligence::config::{self, IntelligenceConfig};
use ax_intelligence::contract::{
    ContextItem, DataClass, Execution, ExecutionContext, ExecutionProfile, GenerationParams,
    IntelligenceAuditEvent, IntelligencePolicy, IntelligenceRequest, IntelligenceResponse,
    ModelCapabilities, ResponseStatus, TaskKind, Usage, CONTRACT_VERSION,
};
use ax_intelligence::engine::{Call, Engine, ModelEntry};
use ax_intelligence::policy::Target;
use ax_intelligence::privacy::ClassRules;
use ax_intelligence::provider::mock::MockProvider;
use ax_intelligence::provider::IntelligenceProvider;
use ax_intelligence::router::{Candidate, HealthBook};
use ax_intelligence::runtime::CancelToken;
use ax_intelligence::storage::{self, Scope};
use ax_intelligence::IntelligenceError;
use serde_json::json;
use sqlx::{Row, SqlitePool};
use tokio::sync::Semaphore;

const NOW: i64 = 1_795_953_600_000;

fn now() -> i64 {
    NOW
}

struct World {
    _dir: tempfile::TempDir,
    config: IntelligenceConfig,
    policy: IntelligencePolicy,
    rules: ClassRules,
    providers: BTreeMap<String, Arc<dyn IntelligenceProvider>>,
    mocks: BTreeMap<String, Arc<MockProvider>>,
    models: Vec<ModelEntry>,
    health: HealthBook,
    project_db: SqlitePool,
    user_db: SqlitePool,
    limiter: Semaphore,
}

fn entry(provider: &str, local: bool, rank: u32, price: Option<(f64, f64)>) -> ModelEntry {
    ModelEntry {
        candidate: Candidate {
            target: Target {
                provider_id: provider.into(),
                model_id: "mock-1".into(),
                local,
            },
            capabilities: ModelCapabilities {
                context_window: Some(100_000),
                input_price: price.map(|p| p.0),
                output_price: price.map(|p| p.1),
                ..ModelCapabilities::default()
            },
            quality_rank: rank,
        },
        price: price.map(|p| Price {
            input: p.0,
            output: p.1,
            currency: "EUR".into(),
            version: "v1".into(),
        }),
    }
}

impl World {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project_db = storage::open_user(&dir.path().join("ax.db")).await.unwrap();
        storage::migrate(&project_db, Scope::Project).await.unwrap();
        let user_db = storage::open_user(&dir.path().join("intelligence.db"))
            .await
            .unwrap();
        storage::migrate(&user_db, Scope::User).await.unwrap();
        Ledger::new(&user_db)
            .set_limit(&BudgetLimit {
                scope: "user".into(),
                scope_id: "*".into(),
                period: Period::Month,
                limit_micros: 10_000_000,
                currency: "EUR".into(),
                hard: true,
            })
            .await
            .unwrap();
        let config = config::parse(&json!({
            "enabled": true, "level": 2,
            "security": {"externalProcessing": true, "allowLoopback": true},
            "capabilities": {"context": {"enabled": true}}
        }))
        .unwrap();
        let policy = IntelligencePolicy {
            schema_version: 1,
            policy_version: "p1".into(),
            external_processing: true,
            allow_internal: false,
            allow_confidential: vec![],
            provider_allowlist: vec![],
            model_allowlist: vec![],
            exclude: vec![],
            max_request_bytes: 100_000,
            max_response_bytes: 100_000,
        };
        let mut world = Self {
            _dir: dir,
            config,
            policy,
            rules: ClassRules::default(),
            providers: BTreeMap::new(),
            mocks: BTreeMap::new(),
            models: Vec::new(),
            health: HealthBook::default(),
            project_db,
            user_db,
            limiter: Semaphore::new(4),
        };
        world.add(
            "primary",
            MockProvider::named("primary"),
            false,
            1,
            Some((2.0, 8.0)),
        );
        world
    }

    fn add(
        &mut self,
        id: &str,
        mock: MockProvider,
        local: bool,
        rank: u32,
        price: Option<(f64, f64)>,
    ) {
        let mock = Arc::new(mock);
        self.providers.insert(id.into(), mock.clone());
        self.mocks.insert(id.into(), mock);
        self.models.retain(|m| m.candidate.target.provider_id != id);
        self.models.push(entry(id, local, rank, price));
        self.models.sort_by_key(|m| m.candidate.quality_rank);
    }

    fn engine(&self) -> Engine<'_> {
        Engine {
            config: &self.config,
            policy: &self.policy,
            rules: &self.rules,
            providers: &self.providers,
            models: &self.models,
            health: &self.health,
            project_db: Some(&self.project_db),
            user_db: Some(&self.user_db),
            limiter: &self.limiter,
            now_ms: &now,
        }
    }

    fn calls(&self, id: &str) -> u64 {
        self.mocks[id].calls()
    }

    async fn run(
        &self,
        request: IntelligenceRequest,
        local: Option<IntelligenceResponse>,
    ) -> Result<IntelligenceResponse, IntelligenceError> {
        let cancel = CancelToken::new();
        self.engine()
            .execute(Call {
                request,
                capability: "context",
                local_answer: local,
                source_revision_hash: "rev1",
                cache_ttl_ms: 60_000,
                max_task_micros: None,
                cache_only: false,
                cancel: &cancel,
            })
            .await
    }

    async fn audit(&self) -> Vec<IntelligenceAuditEvent> {
        sqlx::query("SELECT event_json FROM intelligence_audit ORDER BY id")
            .fetch_all(&self.project_db)
            .await
            .unwrap()
            .iter()
            .map(|row| serde_json::from_str(&row.get::<String, _>("event_json")).unwrap())
            .collect()
    }

    async fn ledger_states(&self) -> Vec<String> {
        Ledger::new(&self.user_db)
            .export(0, i64::MAX)
            .await
            .unwrap()
            .into_iter()
            .map(|row| format!("{}:{}", row.provider_id, row.state))
            .collect()
    }
}

fn request(id: &str, profile: ExecutionProfile) -> IntelligenceRequest {
    IntelligenceRequest {
        schema_version: CONTRACT_VERSION,
        request_id: id.into(),
        task: TaskKind::ContextValidation,
        profile,
        context: ExecutionContext {
            project_id: "proj-a".into(),
            principal: "gary".into(),
            scopes: vec!["ax:context".into()],
            ..Default::default()
        },
        instructions: "Select the items that answer the task.".into(),
        input: vec![
            ContextItem {
                id: "mem_128".into(),
                class: Some(DataClass::Public),
                path: None,
                text: "auth uses passkeys".into(),
                mandatory: false,
            },
            ContextItem {
                id: "rule_1".into(),
                class: Some(DataClass::Public),
                path: None,
                text: "never log tokens".into(),
                mandatory: true,
            },
        ],
        output_schema: None,
        max_output_tokens: 256,
        deadline_ms: 5_000,
        generation: GenerationParams::default(),
        prompt_version: "context/1".into(),
        model: String::new(),
    }
}

fn local_answer() -> IntelligenceResponse {
    IntelligenceResponse {
        schema_version: CONTRACT_VERSION,
        task: TaskKind::ContextValidation,
        request_id: "local".into(),
        project_id: "proj-a".into(),
        status: ResponseStatus::Completed,
        findings: vec![],
        output: Some(
            json!({"relevant_context_ids": ["mem_128", "rule_1"], "by": "existing_context_resolver"}),
        ),
        usage: Usage::default(),
        execution: Execution {
            provider: "deterministic".into(),
            model: "none".into(),
            ..Default::default()
        },
    }
}

#[tokio::test]
async fn a_request_is_paid_for_validated_cached_and_audited() {
    let world = World::new().await;
    let response = world
        .run(request("r1", ExecutionProfile::Balanced), None)
        .await
        .unwrap();
    assert_eq!(response.status, ResponseStatus::Completed);
    assert_eq!(
        (
            response.execution.provider.as_str(),
            response.execution.cached
        ),
        ("primary", false)
    );
    assert_eq!(response.execution.routing[0], "1: primary/mock-1");
    assert_eq!(response.usage.currency, "EUR");
    assert!(response.usage.estimated_cost > 0.0);
    assert!(
        response.usage.actual_cost.unwrap() > 0.0
            && response.usage.actual_cost.unwrap() <= response.usage.estimated_cost
    );
    assert_eq!(world.ledger_states().await, ["primary:settled"]);
    let audit = world.audit().await;
    assert_eq!(audit.len(), 1);
    assert_eq!(
        (
            audit[0].ended_at_step.as_str(),
            audit[0].outcome.as_str(),
            audit[0].principal.as_str(),
            audit[0].cached
        ),
        ("audit", "completed", "gary", false)
    );

    // H6: the same request again is a hit: no provider call, no new spend, still audited.
    let again = world
        .run(request("r2", ExecutionProfile::Balanced), None)
        .await
        .unwrap();
    assert!(again.execution.cached);
    assert_eq!(again.request_id, "r2");
    assert_eq!(again.usage.actual_cost, Some(0.0));
    assert_eq!(again.output, response.output);
    assert_eq!(world.calls("primary"), 1);
    assert_eq!(world.ledger_states().await.len(), 1);
    let audit = world.audit().await;
    assert_eq!(
        (audit.len(), audit[1].cached, audit[1].request_id.as_str()),
        (2, true, "r2")
    );

    // Another source revision is a miss.
    let cancel = CancelToken::new();
    world
        .engine()
        .execute(Call {
            request: request("r3", ExecutionProfile::Balanced),
            capability: "context",
            local_answer: None,
            source_revision_hash: "rev2",
            cache_ttl_ms: 60_000,
            max_task_micros: None,
            cache_only: false,
            cancel: &cancel,
        })
        .await
        .unwrap();
    assert_eq!(world.calls("primary"), 2);
}

#[tokio::test]
async fn f1_the_deterministic_profile_never_calls_a_provider() {
    let world = World::new().await;
    let response = world
        .run(
            request("r1", ExecutionProfile::Deterministic),
            Some(local_answer()),
        )
        .await
        .unwrap();
    assert_eq!(response.execution.provider, "deterministic");
    assert_eq!(response.status, ResponseStatus::Completed);
    assert_eq!(world.calls("primary"), 0);
    assert!(world.ledger_states().await.is_empty());
    assert_eq!(
        world
            .run(request("r2", ExecutionProfile::Deterministic), None)
            .await
            .unwrap_err(),
        IntelligenceError::NoProvider
    );
}

#[tokio::test]
async fn a2_off_does_nothing() {
    let mut world = World::new().await;
    world.config = IntelligenceConfig::default();
    assert_eq!(
        world
            .run(request("r1", ExecutionProfile::Fast), Some(local_answer()))
            .await
            .unwrap_err(),
        IntelligenceError::Disabled
    );
    assert_eq!(world.calls("primary"), 0);
    assert!(world.audit().await.is_empty());
    assert!(world.ledger_states().await.is_empty());
}

#[tokio::test]
async fn a4_offline_makes_no_external_call_and_still_uses_a_model_on_this_machine() {
    let mut world = World::new().await;
    world.add("local", MockProvider::named("local"), true, 5, None);
    world.config.offline = true;
    let response = world
        .run(request("r1", ExecutionProfile::Balanced), None)
        .await
        .unwrap();
    assert_eq!(response.execution.provider, "local");
    assert_eq!(response.usage.actual_cost, Some(0.0));
    assert_eq!(world.calls("primary"), 0);
    assert!(
        world.ledger_states().await.is_empty(),
        "a local model needs no reservation"
    );
    assert!(
        response
            .execution
            .routing
            .iter()
            .any(|line| line == "skipped primary/mock-1: offline_mode"),
        "{:?}",
        response.execution.routing
    );

    let mut only_external = World::new().await;
    only_external.config.offline = true;
    assert_eq!(
        only_external
            .run(request("r1", ExecutionProfile::Balanced), None)
            .await
            .unwrap_err(),
        IntelligenceError::OfflineMode
    );
    assert_eq!(only_external.calls("primary"), 0);
    let audit = only_external.audit().await;
    assert_eq!(
        (audit[0].ended_at_step.as_str(), audit[0].outcome.as_str()),
        ("provider_policy", "offline_mode")
    );
}

#[tokio::test]
async fn a5_level_1_uses_only_a_model_on_this_machine() {
    let mut world = World::new().await;
    world.add("local", MockProvider::named("local"), true, 5, None);
    world.config.level = 1;
    assert_eq!(
        world
            .run(request("r1", ExecutionProfile::Balanced), None)
            .await
            .unwrap()
            .execution
            .provider,
        "local"
    );
    world.config.level = 0;
    assert_eq!(
        world
            .run(request("r2", ExecutionProfile::Balanced), None)
            .await
            .unwrap_err(),
        IntelligenceError::ProviderNotAllowed
    );
    assert_eq!(world.calls("primary"), 0);
}

#[tokio::test]
async fn f6_e14_a_failing_provider_falls_back_to_the_next_allowed_one() {
    let mut world = World::new().await;
    world.add(
        "primary",
        MockProvider::named("primary").failing(IntelligenceError::ProviderUnavailable),
        false,
        1,
        Some((2.0, 8.0)),
    );
    world.add(
        "blocked",
        MockProvider::named("blocked"),
        false,
        2,
        Some((1.0, 1.0)),
    );
    world.add(
        "backup",
        MockProvider::named("backup"),
        false,
        3,
        Some((1.0, 4.0)),
    );
    world.policy.provider_allowlist = vec!["primary".into(), "backup".into()];
    let response = world
        .run(request("r1", ExecutionProfile::Balanced), None)
        .await
        .unwrap();
    assert_eq!(response.execution.provider, "backup");
    assert_eq!(
        (
            world.calls("primary"),
            world.calls("blocked"),
            world.calls("backup")
        ),
        (1, 0, 1)
    );
    let routing = response.execution.routing.join(" | ");
    assert!(
        routing.contains("failed primary/mock-1: provider_unavailable"),
        "{routing}"
    );
    assert!(
        routing.contains("skipped blocked/mock-1: provider_not_allowed"),
        "{routing}"
    );
    assert_eq!(
        world.ledger_states().await,
        ["primary:released", "backup:settled"]
    );
    assert_eq!(world.health.consecutive_failures("primary"), 1);
}

#[tokio::test]
async fn f4_an_open_breaker_keeps_requests_away() {
    let mut world = World::new().await;
    world.add(
        "primary",
        MockProvider::named("primary").failing(IntelligenceError::ProviderOverloaded),
        false,
        1,
        Some((2.0, 8.0)),
    );
    for i in 0..3 {
        assert_eq!(
            world
                .run(request(&format!("r{i}"), ExecutionProfile::Balanced), None)
                .await
                .unwrap_err(),
            IntelligenceError::ProviderOverloaded
        );
    }
    assert_eq!(world.calls("primary"), 3);
    let error = world
        .run(request("r4", ExecutionProfile::Balanced), None)
        .await
        .unwrap_err();
    assert_eq!(error, IntelligenceError::NoProvider);
    assert_eq!(
        world.calls("primary"),
        3,
        "the fourth request never reached the provider"
    );
}

#[tokio::test]
async fn f6_with_no_model_left_the_local_answer_comes_back_as_degraded() {
    let mut world = World::new().await;
    world.add(
        "primary",
        MockProvider::named("primary").failing(IntelligenceError::ProviderUnavailable),
        false,
        1,
        Some((2.0, 8.0)),
    );
    let response = world
        .run(
            request("r1", ExecutionProfile::Balanced),
            Some(local_answer()),
        )
        .await
        .unwrap();
    assert_eq!(response.status, ResponseStatus::Degraded);
    assert_eq!(response.output, local_answer().output);
    assert_eq!(
        response.execution.routing.last().unwrap(),
        "degraded: provider_unavailable"
    );
    assert_eq!(world.audit().await[0].outcome, "degraded");
    assert_eq!(
        world
            .run(request("r2", ExecutionProfile::Balanced), None)
            .await
            .unwrap_err(),
        IntelligenceError::ProviderUnavailable
    );
}

#[tokio::test]
async fn g8_budget_exhausted_falls_back_to_local_only_when_configured() {
    let world = World::new().await;
    Ledger::new(&world.user_db)
        .set_limit(&BudgetLimit {
            scope: "user".into(),
            scope_id: "*".into(),
            period: Period::Month,
            limit_micros: 1,
            currency: "EUR".into(),
            hard: true,
        })
        .await
        .unwrap();
    let response = world
        .run(
            request("r1", ExecutionProfile::Balanced),
            Some(local_answer()),
        )
        .await
        .unwrap();
    assert_eq!(response.status, ResponseStatus::Degraded);
    assert_eq!(
        response.execution.routing.last().unwrap(),
        "degraded: budget"
    );
    assert_eq!(
        world.calls("primary"),
        0,
        "no execution after the reservation failed"
    );
    assert!(world.ledger_states().await.is_empty());

    assert_eq!(
        world
            .run(request("r2", ExecutionProfile::Balanced), None)
            .await
            .unwrap_err(),
        IntelligenceError::BudgetExceeded
    );
    let mut strict = World::new().await;
    strict.config.budget.fallback_to_local = false;
    Ledger::new(&strict.user_db)
        .set_limit(&BudgetLimit {
            scope: "user".into(),
            scope_id: "*".into(),
            period: Period::Month,
            limit_micros: 1,
            currency: "EUR".into(),
            hard: true,
        })
        .await
        .unwrap();
    assert_eq!(
        strict
            .run(
                request("r3", ExecutionProfile::Balanced),
                Some(local_answer())
            )
            .await
            .unwrap_err(),
        IntelligenceError::BudgetExceeded
    );
    assert_eq!(strict.audit().await[0].ended_at_step, "budget");
}

#[tokio::test]
async fn g5_a_model_without_a_price_is_not_called() {
    let mut world = World::new().await;
    world.add("primary", MockProvider::named("primary"), false, 1, None);
    assert_eq!(
        world
            .run(request("r1", ExecutionProfile::Balanced), None)
            .await
            .unwrap_err(),
        IntelligenceError::PriceUnknown
    );
    assert_eq!(world.calls("primary"), 0);
    world.config.budget.unknown_price = Some(30.0);
    let response = world
        .run(request("r2", ExecutionProfile::Balanced), None)
        .await
        .unwrap();
    assert!(response.usage.estimated_cost > 0.0);
    assert_eq!(world.calls("primary"), 1);
}

#[tokio::test]
async fn b3_b4_a_timeout_or_cancel_releases_the_reservation_and_caches_nothing() {
    let mut world = World::new().await;
    world.add(
        "primary",
        MockProvider::named("primary").with_delay(Duration::from_secs(30)),
        false,
        1,
        Some((2.0, 8.0)),
    );
    let mut slow = request("r1", ExecutionProfile::Balanced);
    slow.deadline_ms = 60;
    assert_eq!(
        world.run(slow, Some(local_answer())).await.unwrap_err(),
        IntelligenceError::Timeout
    );
    assert_eq!(world.ledger_states().await, ["primary:released"]);

    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        trigger.cancel();
    });
    let error = world
        .engine()
        .execute(Call {
            request: request("r2", ExecutionProfile::Balanced),
            capability: "context",
            local_answer: None,
            source_revision_hash: "rev1",
            cache_ttl_ms: 60_000,
            max_task_micros: None,
            cache_only: false,
            cancel: &cancel,
        })
        .await
        .unwrap_err();
    assert_eq!(error, IntelligenceError::Cancelled);
    assert_eq!(
        world.ledger_states().await,
        ["primary:released", "primary:released"]
    );
    let cached: i64 = sqlx::query("SELECT COUNT(*) AS n FROM intelligence_results")
        .fetch_one(&world.project_db)
        .await
        .unwrap()
        .get("n");
    assert_eq!(cached, 0);
    let audit = world.audit().await;
    assert_eq!(
        audit.iter().map(|e| e.outcome.as_str()).collect::<Vec<_>>(),
        ["timeout", "cancelled"],
        "one audit row each"
    );
    assert_eq!(audit[1].ended_at_step, "execution");
}

#[tokio::test]
async fn f5_a_rate_limit_inside_the_deadline_is_waited_out_once() {
    let mut world = World::new().await;
    world.add(
        "primary",
        MockProvider::named("primary").fail_first(
            1,
            IntelligenceError::RateLimited {
                retry_after_ms: Some(30),
            },
        ),
        false,
        1,
        Some((2.0, 8.0)),
    );
    let response = world
        .run(request("r1", ExecutionProfile::Balanced), None)
        .await
        .unwrap();
    assert_eq!(world.calls("primary"), 2);
    assert!(
        response
            .execution
            .routing
            .iter()
            .any(|line| line.starts_with("waited 30 ms")),
        "{:?}",
        response.execution.routing
    );
    assert_eq!(world.ledger_states().await, ["primary:settled"]);
    assert_eq!(world.health.consecutive_failures("primary"), 0);

    // A wait longer than the deadline goes to the next candidate instead.
    let mut world = World::new().await;
    world.add(
        "primary",
        MockProvider::named("primary").failing(IntelligenceError::RateLimited {
            retry_after_ms: Some(60_000),
        }),
        false,
        1,
        Some((2.0, 8.0)),
    );
    world.add(
        "backup",
        MockProvider::named("backup"),
        false,
        2,
        Some((1.0, 4.0)),
    );
    let response = world
        .run(request("r2", ExecutionProfile::Balanced), None)
        .await
        .unwrap();
    assert_eq!(response.execution.provider, "backup");
    assert_eq!(world.calls("primary"), 1);
}

#[tokio::test]
async fn f7_at_the_concurrency_limit_a_request_waits_until_its_deadline() {
    let mut world = World::new().await;
    world.add(
        "primary",
        MockProvider::named("primary").with_delay(Duration::from_millis(300)),
        false,
        1,
        Some((2.0, 8.0)),
    );
    world.limiter = Semaphore::new(1);
    let mut second = request("r2", ExecutionProfile::Balanced);
    second.deadline_ms = 80;
    second.input[0].text.push_str(" (other)");
    let (first, second) = tokio::join!(
        world.run(request("r1", ExecutionProfile::Balanced), None),
        async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            world.run(second, None).await
        }
    );
    assert!(first.is_ok());
    assert_eq!(second.unwrap_err(), IntelligenceError::Timeout);
    assert_eq!(world.calls("primary"), 1);
    assert_eq!(
        world.ledger_states().await,
        ["primary:settled", "primary:released"]
    );
}

#[tokio::test]
async fn h4_e8_an_answer_of_the_wrong_shape_is_paid_for_not_cached_and_the_next_model_is_tried() {
    let mut world = World::new().await;
    let schema = json!({"type": "object", "required": ["relevant_context_ids"], "properties": {"relevant_context_ids": {"type": "array", "items": {"type": "string"}}}});
    world.add(
        "primary",
        MockProvider::named("primary")
            .with_fixture(TaskKind::ContextValidation, json!({"oops": true})),
        false,
        1,
        Some((2.0, 8.0)),
    );
    world.add(
        "backup",
        MockProvider::named("backup").with_fixture(
            TaskKind::ContextValidation,
            json!({"relevant_context_ids": ["mem_128", "invented_9"]}),
        ),
        false,
        2,
        Some((1.0, 4.0)),
    );
    let mut req = request("r1", ExecutionProfile::Balanced);
    req.output_schema = Some(schema);
    let response = world.run(req.clone(), None).await.unwrap();
    assert_eq!(response.execution.provider, "backup");
    assert_eq!(
        response.output.unwrap()["relevant_context_ids"],
        json!(["mem_128"]),
        "an id that was never sent is removed"
    );
    assert_eq!(
        world.ledger_states().await,
        ["primary:settled", "backup:settled"],
        "the malformed answer was still paid for"
    );
    let audit = world.audit().await;
    assert_eq!(audit[0].dropped_evidence_ids, 1);
    let rows = sqlx::query(
        "SELECT negative_code FROM intelligence_results ORDER BY created_at_ms, negative_code",
    )
    .fetch_all(&world.project_db)
    .await
    .unwrap();
    let codes: Vec<Option<String>> = rows.iter().map(|row| row.get("negative_code")).collect();
    assert_eq!(codes.len(), 2);
    assert!(codes.contains(&Some("malformed_response".to_string())) && codes.contains(&None));

    // The next request skips the model that just answered wrongly, and hits the cache of the good one.
    req.request_id = "r2".into();
    let again = world.run(req, None).await.unwrap();
    assert!(again.execution.cached);
    assert_eq!((world.calls("primary"), world.calls("backup")), (1, 1));
}

#[tokio::test]
async fn e5_a_secret_never_reaches_any_provider() {
    let mut world = World::new().await;
    world.add("local", MockProvider::named("local"), true, 5, None);
    let mut req = request("r1", ExecutionProfile::Balanced);
    req.input[0].text = "key sk-CANARY-7f3a9c0b1d2e4f56a7b8".into();
    let response = world.run(req.clone(), None).await.unwrap();
    assert_eq!(
        response.output.as_ref().unwrap()["relevant_context_ids"],
        json!(["rule_1"]),
        "the secret item was dropped, the rest went on"
    );
    req.request_id = "r2".into();
    req.input[1].text = "token ghp_abcdefghijklmnopqrstuvwxyz0123456789".into();
    let error = world.run(req, None).await.unwrap_err();
    assert_eq!(error, IntelligenceError::BlockedSecret);
    assert_eq!(world.calls("local"), 0);
    assert!(!format!("{:?}", world.audit().await).contains("CANARY"));
}

#[tokio::test]
async fn e2_a_caller_without_scope_is_refused_before_anything_else() {
    let world = World::new().await;
    let mut req = request("r1", ExecutionProfile::Balanced);
    req.context.scopes.clear();
    assert_eq!(
        world.run(req, Some(local_answer())).await.unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    assert_eq!(world.calls("primary"), 0);
    let audit = world.audit().await;
    assert_eq!(
        (audit.len(), audit[0].ended_at_step.as_str()),
        (1, "authentication")
    );
}

#[tokio::test]
async fn audit_can_be_switched_off_by_the_user() {
    let mut world = World::new().await;
    world.config.security.audit_enabled = false;
    world
        .run(request("r1", ExecutionProfile::Balanced), None)
        .await
        .unwrap();
    assert!(world.audit().await.is_empty());
}

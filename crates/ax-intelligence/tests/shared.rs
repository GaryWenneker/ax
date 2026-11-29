//! Plan 19 (shared collections) and plan 23 (what a Replica may do).

use std::collections::BTreeMap;
use std::sync::Arc;

use ax_intelligence::budget::{Ledger, Price};
use ax_intelligence::config;
use ax_intelligence::contract::{
    ContextItem, DataClass, ExecutionContext, ExecutionProfile, GenerationParams,
    IntelligenceRequest, IntelligenceResponse, ModelCapabilities, ResponseStatus, TaskKind,
    CONTRACT_VERSION,
};
use ax_intelligence::engine::{Call, Engine, ModelEntry};
use ax_intelligence::policy::Target;
use ax_intelligence::privacy::ClassRules;
use ax_intelligence::provider::mock::MockProvider;
use ax_intelligence::provider::IntelligenceProvider;
use ax_intelligence::router::{Candidate, HealthBook};
use ax_intelligence::runtime::CancelToken;
use ax_intelligence::shared::{self, Actor};
use ax_intelligence::storage::{self, Scope};
use ax_intelligence::IntelligenceError;
use serde_json::json;
use sqlx::SqlitePool;
use tokio::sync::Semaphore;

const NOW: i64 = 1_795_953_600_000;

async fn user_db(dir: &tempfile::TempDir) -> SqlitePool {
    let pool = storage::open_user(&dir.path().join("intelligence.db"))
        .await
        .unwrap();
    storage::migrate(&pool, Scope::User).await.unwrap();
    pool
}

fn scopes(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn i12_nothing_is_shared_unless_a_person_shares_it_and_names_who_may_read() {
    let dir = tempfile::tempdir().unwrap();
    let pool = user_db(&dir).await;
    let admin = scopes(&["ax:admin"]);
    let writer = scopes(&["ax:write"]);
    let a = Actor {
        principal: "gary",
        project_id: "proj-a",
        scopes: &admin,
        cross_project_access: true,
    };
    let b = Actor {
        principal: "gary",
        project_id: "proj-b",
        scopes: &admin,
        cross_project_access: true,
    };
    let body = json!({"title": "Rust errors", "text": "Return AxError from library code."});

    // Off by default: with the switch off nobody shares and nobody reads.
    let off = Actor {
        cross_project_access: false,
        ..Actor {
            principal: "gary",
            project_id: "proj-a",
            scopes: &admin,
            cross_project_access: false,
        }
    };
    assert_eq!(
        shared::share(
            &pool,
            &off,
            "conventions",
            "rule",
            "rust-errors",
            &body,
            NOW
        )
        .await
        .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    assert_eq!(
        shared::discover(&pool, "proj-a", false, None)
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    // Sharing needs admin permission and a person.
    let no_admin = Actor {
        principal: "agent",
        project_id: "proj-a",
        scopes: &writer,
        cross_project_access: true,
    };
    assert_eq!(
        shared::share(
            &pool,
            &no_admin,
            "conventions",
            "rule",
            "rust-errors",
            &body,
            NOW
        )
        .await
        .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    let nobody = Actor {
        principal: "",
        project_id: "proj-a",
        scopes: &admin,
        cross_project_access: true,
    };
    assert_eq!(
        shared::share(
            &pool,
            &nobody,
            "conventions",
            "rule",
            "rust-errors",
            &body,
            NOW
        )
        .await
        .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    assert_eq!(
        shared::share(&pool, &a, "conventions", "secret-sauce", "x", &body, NOW)
            .await
            .unwrap_err()
            .code(),
        "config_invalid"
    );

    shared::share(&pool, &a, "conventions", "rule", "rust-errors", &body, NOW)
        .await
        .unwrap();
    shared::share(
        &pool,
        &a,
        "conventions",
        "skill",
        "review",
        &json!({"name": "review"}),
        NOW + 1,
    )
    .await
    .unwrap();

    // The owner reads it; another project does not, and is told nothing.
    let mine = shared::read(&pool, "proj-a", true, "conventions")
        .await
        .unwrap();
    assert_eq!(mine.len(), 2);
    assert_eq!(
        (
            mine[0].owner_project.as_str(),
            mine[0].shared_by.as_str(),
            mine[0].shared_at_ms,
            mine[0].body.clone()
        ),
        ("proj-a", "gary", NOW, body.clone()),
        "provenance travels with the item"
    );
    assert_eq!(
        shared::read(&pool, "proj-b", true, "conventions")
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    assert_eq!(
        shared::read(&pool, "proj-b", true, "no-such-collection")
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied,
        "the same answer for a collection that does not exist"
    );
    assert!(shared::discover(&pool, "proj-b", true, None)
        .await
        .unwrap()
        .is_empty());

    // Another project cannot add to it, grant itself, or take it over.
    assert_eq!(
        shared::share(&pool, &b, "conventions", "rule", "planted", &body, NOW + 2)
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    assert_eq!(
        shared::grant(&pool, &b, "conventions", "proj-b", NOW + 2)
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    assert_eq!(
        shared::revoke(&pool, &b, "conventions", "proj-a")
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    assert!(
        !shared::unshare(&pool, &b, "conventions", "rule", "rust-errors")
            .await
            .unwrap(),
        "not the owner: nothing removed"
    );

    shared::grant(&pool, &a, "conventions", "proj-b", NOW + 3)
        .await
        .unwrap();
    shared::grant(&pool, &a, "conventions", "proj-b", NOW + 4)
        .await
        .unwrap();
    assert_eq!(
        shared::read(&pool, "proj-b", true, "conventions")
            .await
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        shared::discover(&pool, "proj-b", true, Some("skill"))
            .await
            .unwrap()
            .iter()
            .map(|i| i.id.as_str())
            .collect::<Vec<_>>(),
        ["review"]
    );
    assert_eq!(
        shared::read(&pool, "proj-b", false, "conventions")
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied,
        "the reader's own switch must be on too"
    );
    assert!(shared::discover(&pool, "proj-c", true, None)
        .await
        .unwrap()
        .is_empty());
    // A member is still not the owner.
    assert_eq!(
        shared::share(&pool, &b, "conventions", "rule", "planted", &body, NOW + 5)
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );

    // Lifecycle: an item is withdrawn, access is revoked, both at once.
    assert!(shared::unshare(&pool, &a, "conventions", "skill", "review")
        .await
        .unwrap());
    assert_eq!(
        shared::read(&pool, "proj-b", true, "conventions")
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        shared::revoke(&pool, &a, "conventions", "proj-a")
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied,
        "the owner stays"
    );
    assert!(shared::revoke(&pool, &a, "conventions", "proj-b")
        .await
        .unwrap());
    assert!(!shared::revoke(&pool, &a, "conventions", "proj-b")
        .await
        .unwrap());
    assert_eq!(
        shared::read(&pool, "proj-b", true, "conventions")
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied,
        "on the very next read"
    );
    assert_eq!(
        shared::read(&pool, "proj-a", true, "conventions")
            .await
            .unwrap()
            .len(),
        1
    );

    // Each project may have its own collection of the same name? No: a name belongs to its first owner.
    shared::share(&pool, &b, "b-only", "pattern", "p1", &json!({}), NOW)
        .await
        .unwrap();
    assert_eq!(
        shared::read(&pool, "proj-a", true, "b-only")
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
}

// ---- K5: a Replica ------------------------------------------------------------------------

fn request(id: &str, role: &str) -> IntelligenceRequest {
    IntelligenceRequest {
        schema_version: CONTRACT_VERSION,
        request_id: id.into(),
        task: TaskKind::ContextValidation,
        profile: ExecutionProfile::Balanced,
        context: ExecutionContext {
            project_id: "proj-a".into(),
            scopes: vec!["ax:context".into()],
            node_role: role.into(),
            ..Default::default()
        },
        instructions: "Select.".into(),
        input: vec![ContextItem {
            id: format!("item-{id}"),
            class: Some(DataClass::Public),
            path: None,
            text: format!("text for {id}"),
            mandatory: false,
        }],
        output_schema: None,
        max_output_tokens: 1_000,
        deadline_ms: 2_000,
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
        output: Some(json!({"by": "deterministic"})),
        usage: Default::default(),
        execution: Default::default(),
    }
}

#[tokio::test]
async fn k5_a_replica_spends_only_from_its_own_quota_and_otherwise_stays_local() {
    let dir = tempfile::tempdir().unwrap();
    let pool = user_db(&dir).await;
    let config = config::parse(&json!({"enabled": true, "level": 2, "security": {"externalProcessing": true}, "capabilities": {"context": {"enabled": true}}})).unwrap();
    let policy = ax_intelligence::assemble::policy(&config);
    let rules = ClassRules::default();
    let mock = Arc::new(MockProvider::named("primary"));
    let mut providers: BTreeMap<String, Arc<dyn IntelligenceProvider>> = BTreeMap::new();
    providers.insert("primary".into(), mock.clone());
    // 1,000 output tokens at 100.00 per million: about 0.10 per call.
    let models = vec![ModelEntry {
        candidate: Candidate {
            target: Target {
                provider_id: "primary".into(),
                model_id: "mock-1".into(),
                local: false,
            },
            capabilities: ModelCapabilities::default(),
            quality_rank: 1,
        },
        price: Some(Price {
            input: 0.0,
            output: 100.0,
            currency: "EUR".into(),
            version: "v".into(),
        }),
    }];
    let health = HealthBook::default();
    let limiter = Semaphore::new(2);
    let now = || NOW;
    let run = |id: &'static str, role: &'static str, local: bool| {
        let engine = Engine {
            config: &config,
            policy: &policy,
            rules: &rules,
            providers: &providers,
            models: &models,
            health: &health,
            project_db: None,
            user_db: Some(&pool),
            limiter: &limiter,
            now_ms: &now,
        };
        async move {
            let cancel = CancelToken::new();
            engine
                .execute(Call {
                    request: request(id, role),
                    capability: "context",
                    local_answer: local.then(local_answer),
                    source_revision_hash: "r",
                    cache_ttl_ms: 1_000,
                    max_task_micros: None,
                    cache_only: false,
                    cancel: &cancel,
                })
                .await
        }
    };

    // No quota: a Replica makes no external call. With a local answer it degrades to it.
    assert_eq!(
        run("r1", "replica", false).await.unwrap_err(),
        IntelligenceError::BudgetCoordinationUnavailable
    );
    let degraded = run("r2", "replica", true).await.unwrap();
    assert_eq!(degraded.status, ResponseStatus::Degraded);
    assert_eq!(
        degraded.execution.routing.last().unwrap(),
        "degraded: budget_coordination_unavailable"
    );
    assert_eq!(mock.calls(), 0);
    assert!(Ledger::new(&pool)
        .export(0, i64::MAX)
        .await
        .unwrap()
        .is_empty());

    // The Primary and a node without replication are not affected.
    assert!(run("r3", "primary", false).await.is_ok());
    assert!(run("r4", "standalone", false).await.is_ok());
    assert_eq!(mock.calls(), 2);

    // A quota of 0.25 allows two calls of about 0.10 from here, then stops hard.
    let fresh = tempfile::tempdir().unwrap();
    let replica_db = user_db(&fresh).await;
    let mut with_quota = config.clone();
    with_quota.budget.offline_quota = Some(0.25);
    let replica_run = |id: &'static str| {
        let engine = Engine {
            config: &with_quota,
            policy: &policy,
            rules: &rules,
            providers: &providers,
            models: &models,
            health: &health,
            project_db: None,
            user_db: Some(&replica_db),
            limiter: &limiter,
            now_ms: &now,
        };
        async move {
            let cancel = CancelToken::new();
            engine
                .execute(Call {
                    request: request(id, "replica"),
                    capability: "context",
                    local_answer: None,
                    source_revision_hash: "r",
                    cache_ttl_ms: 1_000,
                    max_task_micros: None,
                    cache_only: false,
                    cancel: &cancel,
                })
                .await
        }
    };
    assert!(replica_run("q1").await.is_ok());
    assert!(replica_run("q2").await.is_ok());
    // The mock reports little actual usage, so the settled cost is far below
    // the estimate; fill the quota with open reservations to see the stop.
    let status = Ledger::new(&replica_db).status(NOW).await.unwrap();
    assert_eq!(
        (
            status.len(),
            status[0].limit.limit_micros,
            status[0].limit.hard
        ),
        (1, 250_000, true)
    );
    Ledger::new(&replica_db)
        .reserve(&ax_intelligence::budget::ReserveRequest {
            request_id: "fill".into(),
            project_id: "proj-a".into(),
            capability: "context".into(),
            provider_id: "primary".into(),
            model_id: "mock-1".into(),
            micros: status[0].remaining_micros - 50_000,
            currency: "EUR".into(),
            pricing_version: "v".into(),
            max_task_micros: None,
            now_ms: NOW,
        })
        .await
        .unwrap();
    assert_eq!(
        replica_run("q3").await.unwrap_err(),
        IntelligenceError::BudgetExceeded,
        "the quota is a hard stop"
    );
    assert_eq!(mock.calls(), 4);

    // A project file cannot raise the quota.
    let user = json!({"enabled": true, "level": 2, "budget": {"offlineQuota": 0.25}});
    assert_eq!(
        config::resolve(Some(&user), Some(&json!({"budget": {"offlineQuota": 5.0}}))).config_error,
        Some(IntelligenceError::ConfigEscalation {
            key: "budget.offlineQuota".into()
        })
    );
    assert_eq!(
        config::resolve(Some(&user), Some(&json!({"budget": {"offlineQuota": 0.1}}))).config_error,
        None
    );
}

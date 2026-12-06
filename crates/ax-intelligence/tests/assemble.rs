//! Configuration to a running engine, with a mock provider and no network.

use std::sync::Arc;

use async_trait::async_trait;
use ax_intelligence::assemble::{self, Sources};
use ax_intelligence::config::{self, IntelligenceConfig};
use ax_intelligence::contract::{
    ContextItem, DataClass, ExecutionContext, ExecutionProfile, GenerationParams,
    IntelligenceRequest, ResponseStatus, TaskKind, CONTRACT_VERSION,
};
use ax_intelligence::credentials::{CredentialScope, Credentials, MemoryStore, Secret};
use ax_intelligence::endpoint::{Pinned, Resolve};
use ax_intelligence::engine::{Call, Engine};
use ax_intelligence::provider::http::{HttpRequest, HttpResponse, Transport};
use ax_intelligence::router::HealthBook;
use ax_intelligence::runtime::CancelToken;
use ax_intelligence::IntelligenceError;
use serde_json::{json, Value};
use tokio::sync::Semaphore;

struct Public;

impl Resolve for Public {
    fn resolve(&self, host: &str, _: u16) -> Result<Vec<std::net::IpAddr>, IntelligenceError> {
        Ok(vec![if host == "intranet.example" {
            "10.0.0.5"
        } else {
            "93.184.216.34"
        }
        .parse()
        .unwrap()])
    }
}

/// Answers every generation with a fixed object and remembers the key it saw.
struct Fixed(std::sync::Mutex<Vec<String>>);

#[async_trait]
impl Transport for Fixed {
    async fn send(
        &self,
        request: HttpRequest,
        _: &Pinned,
        _: u64,
    ) -> Result<HttpResponse, IntelligenceError> {
        self.0.lock().unwrap().push(
            request
                .secret_headers
                .first()
                .map(|(_, v)| v.expose().to_string())
                .unwrap_or_default(),
        );
        let body = json!({"choices": [{"message": {"content": "{\"relevant_context_ids\": [\"mem_128\"]}"}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 100, "completion_tokens": 10}});
        Ok(HttpResponse {
            status: 200,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

fn user_config() -> Value {
    json!({
        "enabled": true, "level": 2,
        "security": {"externalProcessing": true, "allowLoopback": true, "exclude": ["vendor/**"], "classification": {"docs/": "public"}},
        "providers": {
            "primary": {"type": "openai", "enabled": true, "credentialRef": "keychain:work"},
            "edge": {"type": "openai-compatible", "enabled": true, "endpoint": "https://llm.example.com/v1", "credentialRef": "env:EDGE_KEY"},
            "lan": {"type": "openai-compatible", "enabled": true, "endpoint": "https://intranet.example/v1"},
            "nowhere": {"type": "openai-compatible", "enabled": true},
            "off": {"type": "anthropic", "enabled": false, "credentialRef": "env:X"},
            "local": {"type": "ollama", "enabled": true},
            "fake": {"type": "mock", "enabled": true}
        },
        "models": {
            "primary": {"big": {"qualityRank": 1, "inputPrice": 2.0, "outputPrice": 8.0, "priceCurrency": "EUR", "jsonSchema": true, "contextWindow": 200000},
                        "unpriced": {"qualityRank": 2}},
            "edge": {"cheap": {"qualityRank": 5, "inputPrice": 0.2, "outputPrice": 0.4, "priceCurrency": "EUR"}},
            "local": {"small": {"qualityRank": 9}}
        },
        "capabilities": {"context": {"enabled": true}}
    })
}

fn sources(transport: Arc<Fixed>, store: Arc<MemoryStore>) -> Sources {
    Sources {
        transport,
        store,
        env: Arc::new(|name: &str| (name == "EDGE_KEY").then(|| "edge-secret".to_string())),
        project_root: None,
        project_id: Some("proj-a".into()),
    }
}

fn request(id: &str) -> IntelligenceRequest {
    IntelligenceRequest {
        schema_version: CONTRACT_VERSION,
        request_id: id.into(),
        task: TaskKind::ContextValidation,
        profile: ExecutionProfile::Balanced,
        context: ExecutionContext {
            project_id: "proj-a".into(),
            scopes: vec!["ax:context".into()],
            ..Default::default()
        },
        instructions: "Select.".into(),
        input: vec![ContextItem {
            id: "mem_128".into(),
            class: Some(DataClass::Public),
            path: None,
            text: "auth uses passkeys".into(),
            mandatory: false,
        }],
        output_schema: None,
        max_output_tokens: 64,
        deadline_ms: 5_000,
        generation: GenerationParams::default(),
        prompt_version: "context/1".into(),
        model: String::new(),
    }
}

#[test]
fn providers_models_policy_and_rules_follow_the_configuration() {
    let config = config::parse(&user_config()).unwrap();
    let built = assemble::assemble(
        &config,
        &sources(
            Arc::new(Fixed(Default::default())),
            Arc::new(MemoryStore::default()),
        ),
        &Public,
    );
    assert_eq!(
        built
            .providers
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["edge", "fake", "local", "primary"]
    );
    assert_eq!(built.skipped, [("lan".to_string(), "config_invalid".to_string()), ("nowhere".to_string(), "endpoint_missing".to_string())], "a private address and a missing endpoint leave a provider out; a disabled one is not mentioned");
    let models: Vec<(String, bool, bool)> = built
        .models
        .iter()
        .map(|m| {
            (
                format!(
                    "{}/{}",
                    m.candidate.target.provider_id, m.candidate.target.model_id
                ),
                m.candidate.target.local,
                m.price.is_some(),
            )
        })
        .collect();
    assert_eq!(
        models,
        [
            ("primary/big".to_string(), false, true),
            ("primary/unpriced".to_string(), false, false),
            ("edge/cheap".to_string(), false, true),
            ("local/small".to_string(), true, false),
            ("fake/mock-1".to_string(), true, false)
        ],
        "ordered by quality rank; only configured models are routed to"
    );
    assert_eq!(
        built.models[0].candidate.capabilities.json_schema,
        Some(true)
    );
    assert_eq!(built.models[0].price.as_ref().unwrap().currency, "EUR");
    assert_eq!(built.rules.exclude, ["vendor/**"]);
    assert_eq!(built.rules.classification["docs/"], DataClass::Public);
    assert!(built.policy.external_processing && !built.policy.allow_internal);
    assert_eq!(
        (
            built.policy.max_request_bytes,
            built.policy.max_response_bytes
        ),
        (262_144, 1_048_576)
    );

    // The policy version follows the policy.
    let mut changed = config.clone();
    changed.security.allow_internal = true;
    assert_ne!(
        assemble::policy(&changed).policy_version,
        built.policy.policy_version
    );
    assert_eq!(
        assemble::policy(&config).policy_version,
        built.policy.policy_version
    );
    let mut unrelated = config.clone();
    unrelated.budget.monthly_limit = 99.0;
    assert_eq!(
        assemble::policy(&unrelated).policy_version,
        built.policy.policy_version
    );
}

#[tokio::test]
async fn an_assembled_engine_runs_a_request_and_resolves_the_key_at_call_time() {
    let dir = tempfile::tempdir().unwrap();
    let project_db = ax_intelligence::storage::open_user(&dir.path().join("ax.db"))
        .await
        .unwrap();
    ax_intelligence::storage::migrate(&project_db, ax_intelligence::storage::Scope::Project)
        .await
        .unwrap();
    let user_db = ax_intelligence::storage::open_user(&dir.path().join("intelligence.db"))
        .await
        .unwrap();
    ax_intelligence::storage::migrate(&user_db, ax_intelligence::storage::Scope::User)
        .await
        .unwrap();

    let config = config::parse(&user_config()).unwrap();
    let transport = Arc::new(Fixed(Default::default()));
    let store = Arc::new(MemoryStore::default());
    let built = assemble::assemble(&config, &sources(transport.clone(), store.clone()), &Public);
    let health = HealthBook::default();
    let limiter = Semaphore::new(config.limits.max_concurrency as usize);
    let now = || 1_795_953_600_000i64;
    let engine = Engine {
        config: &config,
        policy: &built.policy,
        rules: &built.rules,
        providers: &built.providers,
        models: &built.models,
        health: &health,
        project_db: Some(&project_db),
        user_db: Some(&user_db),
        limiter: &limiter,
        now_ms: &now,
    };
    let run = |id: &'static str| {
        let engine = &engine;
        async move {
            let cancel = CancelToken::new();
            engine
                .execute(Call {
                    request: request(id),
                    capability: "context",
                    local_answer: None,
                    source_revision_hash: id,
                    cache_ttl_ms: 1_000,
                    max_task_micros: None,
                    cache_only: false,
                    cancel: &cancel,
                })
                .await
        }
    };

    // No key stored yet for the best model: it is skipped, the next priced one answers.
    let first = run("r1").await.unwrap();
    assert_eq!(
        (
            first.execution.provider.as_str(),
            first.execution.model.as_str()
        ),
        ("edge", "cheap")
    );
    assert!(
        first
            .execution
            .routing
            .iter()
            .any(|line| line == "failed primary/big: credential_missing"),
        "{:?}",
        first.execution.routing
    );
    assert_eq!(
        transport.0.lock().unwrap().as_slice(),
        ["Bearer edge-secret"]
    );

    // Store the key: the very next request uses it, with no rebuild.
    let no_env = |_: &str| None;
    Credentials {
        store: store.as_ref(),
        env: &no_env,
        project_root: None,
        project_id: None,
    }
    .set("work", CredentialScope::User, &Secret::new("first-key"))
    .unwrap();
    let second = run("r2").await.unwrap();
    assert_eq!(
        (second.execution.provider.as_str(), second.status),
        ("primary", ResponseStatus::Completed)
    );
    assert!(second.usage.actual_cost.unwrap() > 0.0);
    Credentials {
        store: store.as_ref(),
        env: &no_env,
        project_root: None,
        project_id: None,
    }
    .set("work", CredentialScope::User, &Secret::new("rotated-key"))
    .unwrap();
    run("r3").await.unwrap();
    assert_eq!(
        transport.0.lock().unwrap().as_slice(),
        [
            "Bearer edge-secret",
            "Bearer first-key",
            "Bearer rotated-key"
        ]
    );
}

#[test]
fn model_records_and_lists_are_validated() {
    let base = user_config();
    let invalid = |change: fn(&mut Value)| {
        let mut value = base.clone();
        change(&mut value);
        match config::parse(&value) {
            Err(IntelligenceError::ConfigInvalid { key, .. }) => key,
            other => panic!("expected config_invalid, got {other:?}"),
        }
    };
    assert_eq!(
        invalid(|v| v["models"]["ghost"] = json!({"m": {}})),
        "models.ghost"
    );
    assert_eq!(
        invalid(|v| v["models"]["edge"]["cheap"]["inputPrice"] = json!(-1)),
        "models.edge.cheap.inputPrice"
    );
    assert_eq!(
        invalid(|v| v["models"]["edge"]["m2"] = json!({"inputPrice": 1.0})),
        "models.edge.m2.outputPrice"
    );
    assert_eq!(
        invalid(|v| v["models"]["edge"]["m2"] = json!({"outputPrice": 1.0})),
        "models.edge.m2.inputPrice"
    );
    assert_eq!(
        invalid(|v| v["models"]["edge"]["cheap"]["priceCurrency"] = json!("GBP")),
        "models.edge.cheap.priceCurrency"
    );
    assert_eq!(
        invalid(|v| v["models"]["edge"]["cheap"]["jsonSchema"] = json!("yes")),
        "models.edge.cheap.jsonSchema"
    );
    assert_eq!(
        invalid(|v| v["models"]["edge"]["cheap"]["apiKey"] = json!("x")),
        "models.edge.cheap.apiKey"
    );
    assert_eq!(
        invalid(|v| v["security"]["exclude"] = json!("vendor")),
        "security.exclude"
    );
    assert_eq!(
        invalid(|v| v["security"]["allowConfidential"] = json!(["teleport"])),
        "security.allowConfidential"
    );
    assert_eq!(
        invalid(|v| v["security"]["classification"] = json!({"docs/": "top-secret"})),
        "security.classification.docs/"
    );
    assert_eq!(
        invalid(|v| v["limits"] = json!({"maxRequestBytes": 0})),
        "limits.maxRequestBytes"
    );
    let parsed = config::parse(&base).unwrap();
    assert_eq!(parsed.models["primary"]["unpriced"].quality_rank, 2);
    assert_eq!(parsed.models["local"]["small"].price_currency, "USD");
    assert_eq!(IntelligenceConfig::default().limits.max_concurrency, 4);
}

#[test]
fn a6_a_project_may_tighten_lists_and_limits_and_never_loosen_them() {
    let user = user_config();
    let ok = |project: Value| config::resolve(Some(&user), Some(&project));
    let tightened = ok(json!({
        "security": {"exclude": ["vendor/**", "secrets/**"], "providerAllowlist": ["primary"], "classification": {"docs/": "confidential", "src/": "internal"}},
        "limits": {"maxRequestBytes": 1000, "maxConcurrency": 1}
    }));
    assert_eq!(tightened.config_error, None);
    assert_eq!(tightened.config.security.exclude.len(), 2);
    assert_eq!(tightened.config.limits.max_request_bytes, 1000);
    for (project, key) in [
        (json!({"security": {"exclude": []}}), "security.exclude"),
        (
            json!({"security": {"exclude": ["other/**"]}}),
            "security.exclude",
        ),
        (
            json!({"security": {"allowConfidential": ["context"]}}),
            "security.allowConfidential",
        ),
        (
            json!({"security": {"classification": {"docs/": "public", "x/": "public"}}}),
            "security.classification",
        ),
        (
            json!({"limits": {"maxRequestBytes": 9999999}}),
            "limits.maxRequestBytes",
        ),
        (
            json!({"limits": {"maxResponseBytes": 99999999}}),
            "limits.maxResponseBytes",
        ),
        (
            json!({"limits": {"maxConcurrency": 64}}),
            "limits.maxConcurrency",
        ),
        (
            json!({"models": {"edge": {"cheap": {"inputPrice": 0.0, "outputPrice": 0.0}}}}),
            "models",
        ),
    ] {
        let loaded = ok(project.clone());
        assert_eq!(
            loaded.config_error,
            Some(IntelligenceError::ConfigEscalation { key: key.into() }),
            "{project}"
        );
        assert!(!loaded.config.enabled);
    }
    // With a user allowlist in place a project can only narrow it.
    let mut listed = user.clone();
    listed["security"]["providerAllowlist"] = json!(["primary", "edge"]);
    assert_eq!(
        config::resolve(
            Some(&listed),
            Some(&json!({"security": {"providerAllowlist": ["edge"]}}))
        )
        .config_error,
        None
    );
    for wider in [json!([]), json!(["primary", "edge", "local"])] {
        let loaded = config::resolve(
            Some(&listed),
            Some(&json!({"security": {"providerAllowlist": wider}})),
        );
        assert_eq!(
            loaded.config_error,
            Some(IntelligenceError::ConfigEscalation {
                key: "security.providerAllowlist".into()
            })
        );
    }
}

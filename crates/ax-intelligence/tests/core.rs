//! Plan 02 of docs/specs/ax-intelligence. Test names carry the scenario id.

use std::time::{Duration, Instant};

use ax_intelligence::config::{self, IntelligenceConfig};
use ax_intelligence::contract::{
    parse_versioned, ContextItem, ExecutionContext, ExecutionProfile, GenerationParams,
    IntelligenceRequest, IntelligenceResponse, ResponseStatus, TaskKind, CONTRACT_VERSION,
};
use ax_intelligence::provider::mock::{MockProvider, MOCK_MODEL_ID, MOCK_PROVIDER_ID};
use ax_intelligence::provider::IntelligenceProvider;
use ax_intelligence::runtime::{self, CancelToken};
use ax_intelligence::IntelligenceError;
use serde_json::{json, Value};

fn request(deadline_ms: u64) -> IntelligenceRequest {
    IntelligenceRequest {
        schema_version: CONTRACT_VERSION,
        request_id: "req-1".into(),
        task: TaskKind::ContextValidation,
        profile: ExecutionProfile::Fast,
        context: ExecutionContext {
            project_id: "proj-a".into(),
            ..ExecutionContext::default()
        },
        instructions: "Select the items that answer the task.".into(),
        input: vec![
            ContextItem {
                id: "mem_128".into(),
                class: None,
                path: None,
                text: "auth uses passkeys".into(),
                mandatory: false,
            },
            ContextItem {
                id: "rule_1".into(),
                class: None,
                path: None,
                text: "never log tokens".into(),
                mandatory: true,
            },
        ],
        output_schema: None,
        max_output_tokens: 256,
        deadline_ms,
        generation: GenerationParams::default(),
        prompt_version: "context/1".into(),
        model: String::new(),
    }
}

/// A user configuration that is on at level 2 with one external provider.
fn user_on() -> Value {
    json!({
        "schemaVersion": 1,
        "enabled": true,
        "level": 2,
        "security": { "externalProcessing": true },
        "providers": {
            "primary": { "type": "openai", "enabled": true, "credentialRef": "env:AX_TEST_KEY" }
        },
        "capabilities": { "context": { "enabled": true, "profile": "fast", "fallback": "deterministic" } }
    })
}

// ---- B1: versioned contracts ------------------------------------------------

#[test]
fn b1_a_request_round_trips_with_its_schema_version() {
    let text = serde_json::to_string(&request(1000)).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["schemaVersion"], json!(1));
    assert_eq!(value["requestId"], json!("req-1"));
    assert_eq!(value["task"], json!("context_validation"));
    let back: IntelligenceRequest = parse_versioned(&text).unwrap();
    assert_eq!(back, request(1000));
}

#[test]
fn b1_a_higher_schema_version_is_refused() {
    let mut value = serde_json::to_value(request(1000)).unwrap();
    value["schemaVersion"] = json!(2);
    let error = parse_versioned::<IntelligenceRequest>(&value.to_string()).unwrap_err();
    assert_eq!(
        error,
        IntelligenceError::UnsupportedSchemaVersion {
            found: 2,
            supported: 1
        }
    );
    assert_eq!(error.code(), "unsupported_schema_version");
}

#[test]
fn b1_an_unknown_field_of_this_version_is_ignored() {
    let mut value = serde_json::to_value(request(1000)).unwrap();
    value["addedLater"] = json!({"x": 1});
    value["context"]["alsoNew"] = json!(true);
    let back: IntelligenceRequest = parse_versioned(&value.to_string()).unwrap();
    assert_eq!(back, request(1000));
}

#[test]
fn b1_a_document_without_a_version_or_with_a_non_number_is_malformed() {
    for bad in [
        json!({"requestId": "x"}),
        json!({"schemaVersion": "1"}),
        json!([1, 2]),
    ] {
        let error = parse_versioned::<IntelligenceRequest>(&bad.to_string()).unwrap_err();
        assert_eq!(error.code(), "malformed_response", "{bad}");
    }
    assert_eq!(
        parse_versioned::<IntelligenceRequest>("{not json")
            .unwrap_err()
            .code(),
        "malformed_response"
    );
}

#[test]
fn b1_schema_version_zero_is_malformed() {
    let mut value = serde_json::to_value(request(1000)).unwrap();
    value["schemaVersion"] = json!(0);
    let error = parse_versioned::<IntelligenceRequest>(&value.to_string()).unwrap_err();
    assert_eq!(error.code(), "malformed_response");
}

/// Property: any version above this build's is refused and any at or below it
/// passes the version check, for 500 generated versions.
#[test]
fn b1_property_version_gate() {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    for _ in 0..500 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let version = (state >> 33) % 5000;
        let mut value = serde_json::to_value(request(1000)).unwrap();
        value["schemaVersion"] = json!(version);
        let result = parse_versioned::<IntelligenceRequest>(&value.to_string());
        if version > u64::from(CONTRACT_VERSION) {
            assert_eq!(
                result.unwrap_err().code(),
                "unsupported_schema_version",
                "version {version}"
            );
        } else if version == 0 {
            assert_eq!(result.unwrap_err().code(), "malformed_response");
        } else {
            assert!(result.is_ok(), "version {version}");
        }
    }
}

// ---- A2, A5, A6: off by default, levels -------------------------------------

#[test]
fn a2_no_configuration_is_off_at_level_0_with_no_error() {
    let loaded = config::resolve(None, None);
    assert_eq!(loaded.config_error, None);
    assert_eq!(loaded.config, IntelligenceConfig::default());
    assert!(!loaded.config.enabled);
    assert_eq!(loaded.config.level, 0);
    assert!(!loaded.config.external_allowed());
    assert!(!loaded.config.local_models_allowed());
    let status = config::status(&loaded);
    assert_eq!(status["enabled"], json!(false));
    assert_eq!(status["level"], json!(0));
    assert_eq!(status["configError"], Value::Null);
}

#[test]
fn a2_loading_writes_nothing_and_needs_no_file() {
    let dir = std::env::temp_dir().join(format!("ax-intel-a2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let missing_user = dir.join("no-such").join("config.json");
    let loaded = config::load(Some(&missing_user), &dir);
    assert_eq!(loaded.config_error, None);
    assert!(!loaded.config.enabled);
    let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
    assert!(entries.is_empty(), "load created {entries:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a2_load_reads_the_intelligence_key_of_both_files() {
    let dir = std::env::temp_dir().join(format!("ax-intel-a2b-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let user = dir.join("config.json");
    std::fs::write(
        &user,
        json!({"index": {}, "intelligence": user_on()}).to_string(),
    )
    .unwrap();
    let root = dir.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("ax.json"),
        json!({"neural": {}, "intelligence": {"level": 1}}).to_string(),
    )
    .unwrap();
    let loaded = config::load(Some(&user), &root);
    assert_eq!(loaded.config_error, None);
    assert!(loaded.config.enabled);
    assert_eq!(loaded.config.level, 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a2_a_file_that_is_not_json_turns_intelligence_off_and_says_so() {
    let dir = std::env::temp_dir().join(format!("ax-intel-a2c-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ax.json"), "{broken").unwrap();
    let loaded = config::load(None, &dir);
    assert!(!loaded.config.enabled);
    assert_eq!(
        loaded.config_error.as_ref().map(|e| e.code()),
        Some("config_invalid")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a5_external_needs_on_level_2_external_processing_and_not_offline() {
    let base = user_on();
    assert!(config::resolve(Some(&base), None).config.external_allowed());
    for (key, value) in [
        ("level", json!(0)),
        ("level", json!(1)),
        ("enabled", json!(false)),
        ("offline", json!(true)),
    ] {
        let mut changed = base.clone();
        changed[key] = value.clone();
        let loaded = config::resolve(Some(&changed), None);
        assert_eq!(loaded.config_error, None, "{key}={value}");
        assert!(!loaded.config.external_allowed(), "{key}={value}");
    }
    let mut no_external = base.clone();
    no_external["security"]["externalProcessing"] = json!(false);
    assert!(!config::resolve(Some(&no_external), None)
        .config
        .external_allowed());
}

#[test]
fn a5_local_models_need_level_1_and_the_loopback_switch() {
    let mut user = json!({"enabled": true, "level": 1, "security": {"allowLoopback": true}});
    assert!(config::resolve(Some(&user), None)
        .config
        .local_models_allowed());
    assert!(!config::resolve(Some(&user), None).config.external_allowed());
    user["security"]["allowLoopback"] = json!(false);
    assert!(!config::resolve(Some(&user), None)
        .config
        .local_models_allowed());
    user["security"]["allowLoopback"] = json!(true);
    user["level"] = json!(0);
    assert!(!config::resolve(Some(&user), None)
        .config
        .local_models_allowed());
}

#[test]
fn a6_a_project_may_lower_the_level_disable_a_capability_and_go_offline() {
    let project =
        json!({"level": 1, "offline": true, "capabilities": {"context": {"enabled": false}}});
    let loaded = config::resolve(Some(&user_on()), Some(&project));
    assert_eq!(loaded.config_error, None);
    assert!(loaded.config.enabled);
    assert_eq!(loaded.config.level, 1);
    assert!(loaded.config.offline);
    assert!(!loaded.config.capabilities["context"].enabled);
    assert_eq!(loaded.config.providers["primary"].kind, "openai");
}

#[test]
fn a6_a_project_that_widens_the_users_settings_is_rejected() {
    let cases = [
        (json!({"level": 3}), "level"),
        (
            json!({"security": {"allowInternal": true}}),
            "security.allowInternal",
        ),
        (
            json!({"security": {"crossProjectAccess": true}}),
            "security.crossProjectAccess",
        ),
        (
            json!({"providers": {"other": {"type": "anthropic", "enabled": true, "credentialRef": "env:X"}}}),
            "providers.other",
        ),
    ];
    for (project, key) in cases {
        let loaded = config::resolve(Some(&user_on()), Some(&project));
        assert_eq!(
            loaded.config_error,
            Some(IntelligenceError::ConfigEscalation { key: key.into() }),
            "{project}"
        );
        assert!(
            !loaded.config.enabled,
            "escalation must leave intelligence off: {project}"
        );
    }
    let user_off = json!({"enabled": false, "level": 2});
    let loaded = config::resolve(Some(&user_off), Some(&json!({"enabled": true})));
    assert_eq!(
        loaded.config_error,
        Some(IntelligenceError::ConfigEscalation {
            key: "enabled".into()
        })
    );
    let user_offline = json!({"enabled": true, "level": 2, "offline": true});
    let loaded = config::resolve(Some(&user_offline), Some(&json!({"offline": false})));
    assert_eq!(
        loaded.config_error,
        Some(IntelligenceError::ConfigEscalation {
            key: "offline".into()
        })
    );
}

// ---- B2: validation ----------------------------------------------------------

fn invalid_key(value: Value) -> String {
    match config::parse(&value) {
        Err(IntelligenceError::ConfigInvalid { key, .. }) => key,
        other => panic!("expected config_invalid for {value}, got {other:?}"),
    }
}

#[test]
fn b2_each_invalid_setting_is_named() {
    assert_eq!(
        invalid_key(json!({"providers": {"p": {"type": "skynet"}}})),
        "providers.p.type"
    );
    assert_eq!(
        invalid_key(json!({"providers": {"p": {}}})),
        "providers.p.type"
    );
    assert_eq!(
        invalid_key(json!({"budget": {"monthlyLimit": -1}})),
        "budget.monthlyLimit"
    );
    assert_eq!(
        invalid_key(json!({"budget": {"monthlyLimit": "ten"}})),
        "budget.monthlyLimit"
    );
    assert_eq!(
        invalid_key(json!({"budget": {"currency": "GBP"}})),
        "budget.currency"
    );
    assert_eq!(
        invalid_key(json!({"budget": {"usdPerEur": 0}})),
        "budget.usdPerEur"
    );
    assert_eq!(invalid_key(json!({"level": 5})), "level");
    assert_eq!(invalid_key(json!({"level": -1})), "level");
    assert_eq!(invalid_key(json!({"level": 1.5})), "level");
    assert_eq!(invalid_key(json!({"enabled": "yes"})), "enabled");
    assert_eq!(
        invalid_key(json!({"capabilities": {"memory": {"profile": "wizard"}}})),
        "capabilities.memory.profile"
    );
    assert_eq!(
        invalid_key(json!({"capabilities": {"teleport": {}}})),
        "capabilities.teleport"
    );
    assert_eq!(
        invalid_key(json!({"profiles": {"mine": {"provider": "ghost", "model": "m"}}})),
        "profiles.mine.provider"
    );
    assert_eq!(invalid_key(json!({"schemaVersion": 2})), "schemaVersion");
    assert_eq!(invalid_key(json!("on")), "intelligence");
}

#[test]
fn b2_a_custom_profile_that_names_a_configured_provider_is_accepted() {
    let value = json!({
        "providers": {"local": {"type": "ollama", "enabled": true, "endpoint": "http://127.0.0.1:11434"}},
        "profiles": {"mine": {"provider": "local", "model": "some-model"}},
        "capabilities": {"memory": {"profile": "mine"}}
    });
    let parsed = config::parse(&value).unwrap();
    assert_eq!(parsed.capabilities["memory"].profile, "mine");
    assert!(
        parsed.providers["local"].local,
        "ollama is a local provider"
    );
    assert!(
        !parsed.capabilities["memory"].enabled,
        "a capability is off until enabled"
    );
    assert_eq!(parsed.budget.monthly_limit, 10.0);
    assert_eq!(parsed.budget.currency, "EUR");
}

#[test]
fn b2_an_invalid_configuration_leaves_intelligence_off_and_reports_it() {
    let mut user = user_on();
    user["level"] = json!(9);
    let loaded = config::resolve(Some(&user), None);
    assert_eq!(loaded.config, IntelligenceConfig::default());
    assert_eq!(
        loaded.config_error.as_ref().map(|e| e.code()),
        Some("config_invalid")
    );
    let status = config::status(&loaded);
    assert_eq!(status["enabled"], json!(false));
    assert_eq!(status["configError"]["code"], json!("config_invalid"));
    assert_eq!(status["configError"]["key"], json!("level"));
}

#[test]
fn d4_a_literal_credential_is_refused_and_not_echoed() {
    let canary = "sk-CANARY-0123456789abcdef";
    for provider in [
        json!({"type": "openai", "credentialRef": canary}),
        json!({"type": "openai", "apiKey": canary}),
        json!({"type": "openai", "credentialRef": "env:OK", "headers": {"authorization": canary}}),
    ] {
        let value = json!({"providers": {"p": provider}});
        let error = config::parse(&value).unwrap_err();
        assert_eq!(error.code(), "config_invalid");
        assert!(
            !format!("{error} {error:?}").contains("CANARY"),
            "{error:?}"
        );
        let loaded = config::resolve(Some(&value), None);
        assert!(!config::status(&loaded).to_string().contains("CANARY"));
    }
    for good in [
        "env:OPENAI_API_KEY",
        "keychain:work",
        "file:/run/secrets/key",
    ] {
        let value = json!({"providers": {"p": {"type": "openai", "credentialRef": good}}});
        assert_eq!(
            config::parse(&value).unwrap().providers["p"]
                .credential_ref
                .as_deref(),
            Some(good)
        );
    }
    for bad in ["env:", "file:relative/path", "keychain:", "vault:x"] {
        let value = json!({"providers": {"p": {"type": "openai", "credentialRef": bad}}});
        assert_eq!(invalid_key(value), "providers.p.credentialRef", "{bad}");
    }
}

#[test]
fn status_never_prints_a_credential_reference_target() {
    let loaded = config::resolve(Some(&user_on()), None);
    let status = config::status(&loaded);
    assert_eq!(status["providers"]["primary"]["type"], json!("openai"));
    assert_eq!(status["providers"]["primary"]["credential"], json!("env"));
    assert!(!status.to_string().contains("AX_TEST_KEY"));
}

// ---- B5: mock ------------------------------------------------------------------

#[tokio::test]
async fn b5_the_mock_gives_the_same_response_for_the_same_request() {
    let mock = MockProvider::new();
    let first = mock.execute(request(1000)).await.unwrap();
    let second = MockProvider::new().execute(request(1000)).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(first.schema_version, CONTRACT_VERSION);
    assert_eq!(first.status, ResponseStatus::Completed);
    assert_eq!(first.request_id, "req-1");
    assert_eq!(first.project_id, "proj-a");
    assert_eq!(first.task, TaskKind::ContextValidation);
    assert_eq!(first.execution.provider, MOCK_PROVIDER_ID);
    assert_eq!(first.execution.model, MOCK_MODEL_ID);
    assert!(!first.execution.cached);
    assert!(first.usage.input_tokens > 0);
    assert_eq!(
        first.output.as_ref().unwrap()["relevant_context_ids"],
        json!(["mem_128", "rule_1"])
    );

    let mut other = request(1000);
    other.input[0].text.push_str(" and webauthn");
    let third = mock.execute(other).await.unwrap();
    assert_ne!(
        first.output.as_ref().unwrap()["digest"],
        third.output.as_ref().unwrap()["digest"]
    );
    assert_eq!(mock.calls(), 2);
}

#[tokio::test]
async fn b5_the_mock_returns_its_fixture_and_its_injected_failure() {
    let fixture = json!({"relevant_context_ids": ["mem_128"], "confidence": 0.94});
    let mock = MockProvider::new().with_fixture(TaskKind::ContextValidation, fixture.clone());
    assert_eq!(
        mock.execute(request(1000)).await.unwrap().output,
        Some(fixture)
    );

    let failing = MockProvider::new().failing(IntelligenceError::RateLimited {
        retry_after_ms: Some(50),
    });
    assert_eq!(
        failing.execute(request(1000)).await.unwrap_err(),
        IntelligenceError::RateLimited {
            retry_after_ms: Some(50)
        }
    );

    let models = MockProvider::new().models().await.unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].model_id, MOCK_MODEL_ID);
    assert_eq!(
        models[0].capabilities.input_price,
        Some(0.0),
        "the mock has a known price of zero"
    );
    assert!(MockProvider::new().health().await.unwrap().reachable);
}

#[test]
fn b5_a_response_round_trips() {
    let text = json!({
        "schemaVersion": 1, "task": "specification_validation", "requestId": "r", "projectId": "p",
        "status": "completed",
        "findings": [{"severity": "warning", "type": "specification_drift", "status": "suspected",
            "description": "d", "sourceIds": ["spec-1"], "evidence": [], "recommendedAction": "review_implementation"}],
        "usage": {"inputTokens": 0, "outputTokens": 0, "estimatedCost": 0},
        "execution": {"provider": "configured-provider", "model": "configured-model", "cached": false, "latencyMs": 0}
    })
    .to_string();
    let response: IntelligenceResponse = parse_versioned(&text).unwrap();
    assert_eq!(response.findings[0].kind, "specification_drift");
    let again: IntelligenceResponse =
        parse_versioned(&serde_json::to_string(&response).unwrap()).unwrap();
    assert_eq!(again, response);
}

// ---- B3, B4: deadline and cancel -------------------------------------------------

#[tokio::test]
async fn b3_a_request_past_its_deadline_ends_as_timeout() {
    let mock = MockProvider::new().with_delay(Duration::from_secs(30));
    let started = Instant::now();
    let error = runtime::run(&mock, request(50), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(error, IntelligenceError::Timeout);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(mock.calls(), 1);
}

#[tokio::test]
async fn b3_a_request_inside_its_deadline_returns_the_response_with_latency() {
    let mock = MockProvider::new().with_delay(Duration::from_millis(20));
    let response = runtime::run(&mock, request(5000), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(response.status, ResponseStatus::Completed);
    assert!(
        response.execution.latency_ms >= 20,
        "latency {}",
        response.execution.latency_ms
    );
}

#[tokio::test]
async fn b3_a_zero_deadline_is_refused_before_the_provider_is_called() {
    let mock = MockProvider::new();
    assert_eq!(
        runtime::run(&mock, request(0), &CancelToken::new())
            .await
            .unwrap_err(),
        IntelligenceError::Timeout
    );
    assert_eq!(mock.calls(), 0);
}

#[tokio::test]
async fn b4_cancelling_a_running_request_ends_it_as_cancelled() {
    let mock = MockProvider::new().with_delay(Duration::from_secs(30));
    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        trigger.cancel();
    });
    let started = Instant::now();
    let error = runtime::run(&mock, request(60_000), &cancel)
        .await
        .unwrap_err();
    assert_eq!(error, IntelligenceError::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn b4_a_token_cancelled_before_the_call_never_reaches_the_provider() {
    let mock = MockProvider::new();
    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(
        runtime::run(&mock, request(1000), &cancel)
            .await
            .unwrap_err(),
        IntelligenceError::Cancelled
    );
    assert_eq!(mock.calls(), 0);
}

#[tokio::test]
async fn b3_a_provider_error_passes_through_unchanged() {
    let mock = MockProvider::new().failing(IntelligenceError::ProviderOverloaded);
    assert_eq!(
        runtime::run(&mock, request(1000), &CancelToken::new())
            .await
            .unwrap_err(),
        IntelligenceError::ProviderOverloaded
    );
}

#[test]
fn every_error_has_a_distinct_stable_code() {
    let all = [
        IntelligenceError::Disabled,
        IntelligenceError::ConfigInvalid {
            key: "k".into(),
            reason: "r".into(),
        },
        IntelligenceError::ConfigEscalation { key: "k".into() },
        IntelligenceError::UnsupportedSchemaVersion {
            found: 2,
            supported: 1,
        },
        IntelligenceError::Timeout,
        IntelligenceError::Cancelled,
        IntelligenceError::OfflineMode,
        IntelligenceError::PermissionDenied,
        IntelligenceError::ProviderNotAllowed,
        IntelligenceError::AuthFailed,
        IntelligenceError::ModelNotFound,
        IntelligenceError::RateLimited {
            retry_after_ms: None,
        },
        IntelligenceError::ProviderUnavailable,
        IntelligenceError::ProviderOverloaded,
        IntelligenceError::MalformedResponse("x".into()),
        IntelligenceError::BudgetExceeded,
        IntelligenceError::PriceUnknown,
        IntelligenceError::CurrencyRateMissing,
        IntelligenceError::CredentialStoreUnavailable,
        IntelligenceError::BlockedSecret,
        IntelligenceError::TooLarge,
        IntelligenceError::NoProvider,
        IntelligenceError::BudgetCoordinationUnavailable,
        IntelligenceError::Storage("x".into()),
    ];
    let codes: std::collections::BTreeSet<_> = all.iter().map(|e| e.code()).collect();
    assert_eq!(codes.len(), all.len());
    assert!(codes
        .iter()
        .all(|c| c.chars().all(|ch| ch.is_ascii_lowercase() || ch == '_')));
}

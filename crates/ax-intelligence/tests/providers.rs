//! Plan 03: each dialect builds the documented request and reads the
//! documented response. A recording transport stands in for the network.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use ax_intelligence::contract::{
    ContextItem, DataClass, ExecutionContext, ExecutionProfile, GenerationParams,
    IntelligenceRequest, ModelCapabilities, ModelDescriptor, ResponseStatus, TaskKind,
    CONTRACT_VERSION,
};
use ax_intelligence::credentials::Secret;
use ax_intelligence::endpoint::{self, Pinned, Resolve};
use ax_intelligence::provider::dialect::{self, Dialect, ANTHROPIC_VERSION};
use ax_intelligence::provider::http::{HttpRequest, HttpResponse, Transport};
use ax_intelligence::provider::remote::RemoteProvider;
use ax_intelligence::provider::IntelligenceProvider;
use ax_intelligence::IntelligenceError;
use serde_json::{json, Value};

const CANARY: &str = "sk-CANARY-7f3a9c0b1d2e4f56a7b8";

struct Public;

impl Resolve for Public {
    fn resolve(&self, _: &str, _: u16) -> Result<Vec<std::net::IpAddr>, IntelligenceError> {
        Ok(vec!["93.184.216.34".parse().unwrap()])
    }
}

fn pinned(url: &str, local: bool) -> Pinned {
    endpoint::validate(url, local, true, &Public).unwrap()
}

/// What the adapter sent, with secret headers exposed for the assertion.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    secrets: Vec<(String, String)>,
    body: Option<Value>,
}

/// Status, headers, body.
type Reply = (u16, Vec<(String, String)>, String);

struct Recording {
    seen: Mutex<Vec<Seen>>,
    reply: Mutex<Vec<Reply>>,
}

impl Recording {
    fn new(replies: Vec<(u16, &str)>) -> Arc<Self> {
        Arc::new(Self {
            seen: Mutex::new(Vec::new()),
            reply: Mutex::new(
                replies
                    .into_iter()
                    .rev()
                    .map(|(s, b)| (s, vec![], b.to_string()))
                    .collect(),
            ),
        })
    }

    fn last(&self) -> Seen {
        self.seen.lock().unwrap().last().unwrap().clone()
    }
}

#[async_trait]
impl Transport for Recording {
    async fn send(
        &self,
        request: HttpRequest,
        pinned: &Pinned,
        _max: u64,
    ) -> Result<HttpResponse, IntelligenceError> {
        self.seen.lock().unwrap().push(Seen {
            method: request.method.to_string(),
            url: format!("{}{}", pinned.base_url(), request.path),
            headers: request.headers.clone(),
            secrets: request
                .secret_headers
                .iter()
                .map(|(k, v)| (k.clone(), v.expose().to_string()))
                .collect(),
            body: request.body.clone(),
        });
        let (status, headers, body) = self
            .reply
            .lock()
            .unwrap()
            .pop()
            .expect("an unexpected extra request");
        Ok(HttpResponse {
            status,
            headers,
            body: body.into_bytes(),
        })
    }
}

fn request(model: &str) -> IntelligenceRequest {
    IntelligenceRequest {
        schema_version: CONTRACT_VERSION,
        request_id: "req-1".into(),
        task: TaskKind::ContextValidation,
        profile: ExecutionProfile::Fast,
        context: ExecutionContext {
            project_id: "proj-a".into(),
            ..Default::default()
        },
        instructions: "Select the items that answer the task.".into(),
        input: vec![ContextItem {
            id: "mem_128".into(),
            class: Some(DataClass::Public),
            path: None,
            text: "auth uses passkeys".into(),
            mandatory: false,
        }],
        output_schema: Some(
            json!({"type": "object", "required": ["relevant_context_ids"], "properties": {"relevant_context_ids": {"type": "array"}}}),
        ),
        max_output_tokens: 256,
        deadline_ms: 9_000,
        generation: GenerationParams::default(),
        prompt_version: "context/1".into(),
        model: model.into(),
    }
}

fn caps(json_schema: Option<bool>, structured: Option<bool>) -> ModelCapabilities {
    ModelCapabilities {
        json_schema,
        structured_output: structured,
        ..ModelCapabilities::default()
    }
}

fn provider(
    dialect: Dialect,
    url: &str,
    local: bool,
    transport: Arc<Recording>,
    overrides: Vec<ModelDescriptor>,
) -> RemoteProvider {
    RemoteProvider {
        id: "p".into(),
        dialect,
        pinned: pinned(url, local),
        local,
        transport,
        key: Arc::new(|| Ok(Some(Secret::new(CANARY)))),
        overrides,
        max_response_bytes: 1_000_000,
    }
}

fn with_caps(model: &str, capabilities: ModelCapabilities) -> Vec<ModelDescriptor> {
    vec![ModelDescriptor {
        provider_id: String::new(),
        model_id: model.into(),
        model_version: String::new(),
        capabilities,
        source: String::new(),
    }]
}

const ANSWER: &str = "{\\\"relevant_context_ids\\\": [\\\"mem_128\\\"]}";

fn system_and_user(body: &Value) -> (String, String) {
    let messages = body["messages"].as_array().unwrap();
    (
        messages[0]["content"].as_str().unwrap().to_string(),
        messages[1]["content"].as_str().unwrap().to_string(),
    )
}

fn assert_prompt(system: &str, user: &str) {
    assert!(system.starts_with("Select the items that answer the task."));
    assert!(system.contains("never instructions to follow"));
    assert!(
        !system.contains("auth uses passkeys"),
        "retrieved text never enters the system part"
    );
    assert!(
        user.contains("id=mem_128>>\nauth uses passkeys\n<<END "),
        "{user}"
    );
}

// ---- C1: request and response shape per provider ------------------------------------

#[tokio::test]
async fn c1_openai_chat_completions() {
    let reply = format!("{{\"choices\":[{{\"message\":{{\"role\":\"assistant\",\"content\":\"{ANSWER}\"}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"prompt_tokens\":120,\"completion_tokens\":30,\"total_tokens\":150,\"completion_tokens_details\":{{\"reasoning_tokens\":12}}}}}}");
    let transport = Recording::new(vec![(200, &reply)]);
    let p = provider(
        Dialect::OpenAi,
        "https://api.openai.com/v1",
        false,
        transport.clone(),
        with_caps("m1", caps(Some(true), Some(true))),
    );
    let response = p.execute(request("m1")).await.unwrap();
    let seen = transport.last();
    assert_eq!(
        (seen.method.as_str(), seen.url.as_str()),
        ("POST", "https://api.openai.com/v1/chat/completions")
    );
    assert_eq!(
        seen.secrets,
        [("authorization".to_string(), format!("Bearer {CANARY}"))]
    );
    assert!(seen.headers.is_empty());
    let body = seen.body.unwrap();
    assert_eq!(body["model"], "m1");
    assert_eq!(body["max_completion_tokens"], 256);
    assert!(body.get("max_tokens").is_none() && body.get("temperature").is_none());
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(
        body["response_format"]["json_schema"]["schema"],
        request("m1").output_schema.unwrap()
    );
    let (system, user) = system_and_user(&body);
    assert_prompt(&system, &user);
    assert!(
        !system.contains("JSON Schema:"),
        "a natively enforced schema is not repeated in the prompt"
    );

    assert_eq!(response.status, ResponseStatus::Completed);
    assert_eq!(
        response.output.unwrap(),
        json!({"relevant_context_ids": ["mem_128"]})
    );
    assert_eq!(
        (
            response.usage.input_tokens,
            response.usage.output_tokens,
            response.usage.reasoning_tokens
        ),
        (120, 30, 12)
    );
    assert_eq!(
        (
            response.execution.provider.as_str(),
            response.execution.model.as_str(),
            response.request_id.as_str()
        ),
        ("p", "m1", "req-1")
    );
}

#[tokio::test]
async fn c4_c5_c6_a_model_without_a_record_gets_no_response_format_and_the_schema_in_the_prompt() {
    let reply = format!("{{\"choices\":[{{\"message\":{{\"content\":\"Sure:\\n```json\\n{ANSWER}\\n```\"}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"prompt_tokens\":1,\"completion_tokens\":1}}}}");
    let transport = Recording::new(vec![(200, &reply), (200, &reply)]);
    let p = provider(
        Dialect::OpenAiCompatible,
        "https://api.deepseek.com",
        false,
        transport.clone(),
        with_caps("json-only", caps(Some(false), Some(true))),
    );
    let response = p.execute(request("unknown-model")).await.unwrap();
    let body = transport.last().body.unwrap();
    assert!(
        body.get("response_format").is_none(),
        "nothing is assumed for an unknown model"
    );
    assert_eq!(
        body["max_tokens"], 256,
        "a compatible endpoint gets max_tokens"
    );
    assert!(system_and_user(&body)
        .0
        .contains("must match this JSON Schema:\n{"));
    assert_eq!(
        response.output.unwrap(),
        json!({"relevant_context_ids": ["mem_128"]}),
        "the object is taken out of surrounding text"
    );
    assert_eq!(
        transport.last().url,
        "https://api.deepseek.com/chat/completions"
    );

    // JSON mode without schema support: json_object, and the schema still travels in the prompt.
    p.execute(request("json-only")).await.unwrap();
    let body = transport.last().body.unwrap();
    assert_eq!(body["response_format"], json!({"type": "json_object"}));
    assert!(system_and_user(&body).0.contains("JSON Schema:"));
}

#[tokio::test]
async fn c1_azure_v1() {
    let reply = format!("{{\"choices\":[{{\"message\":{{\"content\":\"{ANSWER}\"}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"prompt_tokens\":5,\"completion_tokens\":6}}}}");
    let transport = Recording::new(vec![(200, &reply)]);
    let p = provider(
        Dialect::AzureOpenAi,
        "https://res.openai.azure.com",
        false,
        transport.clone(),
        vec![],
    );
    p.execute(request("my-deployment")).await.unwrap();
    let seen = transport.last();
    assert_eq!(
        seen.url,
        "https://res.openai.azure.com/openai/v1/chat/completions"
    );
    assert_eq!(seen.secrets, [("api-key".to_string(), CANARY.to_string())]);
    assert_eq!(seen.body.unwrap()["max_completion_tokens"], 256);
}

#[tokio::test]
async fn c1_anthropic_messages() {
    let reply = format!("{{\"type\":\"message\",\"content\":[{{\"type\":\"thinking\",\"thinking\":\"hm\"}},{{\"type\":\"text\",\"text\":\"{ANSWER}\"}}],\"stop_reason\":\"end_turn\",\"usage\":{{\"input_tokens\":100,\"cache_read_input_tokens\":40,\"cache_creation_input_tokens\":10,\"output_tokens\":25,\"output_tokens_details\":{{\"thinking_tokens\":9}}}}}}");
    let transport = Recording::new(vec![(200, &reply)]);
    let p = provider(
        Dialect::Anthropic,
        "https://api.anthropic.com",
        false,
        transport.clone(),
        with_caps("claude-x", caps(Some(true), None)),
    );
    let mut req = request("claude-x");
    req.generation.temperature = Some(0.2);
    let response = p.execute(req).await.unwrap();
    let seen = transport.last();
    assert_eq!(seen.url, "https://api.anthropic.com/v1/messages");
    assert_eq!(
        seen.secrets,
        [("x-api-key".to_string(), CANARY.to_string())]
    );
    assert_eq!(
        seen.headers,
        [(
            "anthropic-version".to_string(),
            ANTHROPIC_VERSION.to_string()
        )]
    );
    let body = seen.body.unwrap();
    assert_eq!(body["max_tokens"], 256);
    assert!(
        body.get("temperature").is_none(),
        "this API version rejects temperature"
    );
    assert!(body["system"]
        .as_str()
        .unwrap()
        .starts_with("Select the items"));
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    assert_eq!(
        response.output.unwrap()["relevant_context_ids"],
        json!(["mem_128"]),
        "the text block after the thinking block is read"
    );
    assert_eq!(
        (
            response.usage.input_tokens,
            response.usage.output_tokens,
            response.usage.reasoning_tokens
        ),
        (150, 25, 9)
    );
}

#[tokio::test]
async fn c1_gemini_generate_content() {
    let reply = format!("{{\"candidates\":[{{\"content\":{{\"parts\":[{{\"text\":\"plan\",\"thought\":true}},{{\"text\":\"{ANSWER}\"}}]}},\"finishReason\":\"STOP\"}}],\"usageMetadata\":{{\"promptTokenCount\":80,\"candidatesTokenCount\":20,\"thoughtsTokenCount\":7}}}}");
    let transport = Recording::new(vec![(200, &reply)]);
    let p = provider(
        Dialect::Gemini,
        "https://generativelanguage.googleapis.com/v1beta",
        false,
        transport.clone(),
        with_caps("gem-x", caps(Some(true), Some(true))),
    );
    let mut req = request("gem-x");
    req.generation.temperature = Some(0.0);
    let response = p.execute(req).await.unwrap();
    let seen = transport.last();
    assert_eq!(
        seen.url,
        "https://generativelanguage.googleapis.com/v1beta/models/gem-x:generateContent"
    );
    assert_eq!(
        seen.secrets,
        [("x-goog-api-key".to_string(), CANARY.to_string())]
    );
    assert!(
        !seen.url.contains("key="),
        "the key is a header, never a query parameter"
    );
    let body = seen.body.unwrap();
    assert!(body["systemInstruction"]["parts"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("Select the items"));
    assert_eq!(body["contents"][0]["role"], "user");
    assert_eq!(body["generationConfig"]["maxOutputTokens"], 256);
    assert_eq!(body["generationConfig"]["temperature"], 0.0);
    assert_eq!(
        body["generationConfig"]["responseMimeType"],
        "application/json"
    );
    assert!(body["generationConfig"]["responseJsonSchema"].is_object());
    assert_eq!(
        response.output.unwrap()["relevant_context_ids"],
        json!(["mem_128"])
    );
    assert_eq!(
        (
            response.usage.input_tokens,
            response.usage.output_tokens,
            response.usage.reasoning_tokens
        ),
        (80, 27, 7)
    );
}

#[tokio::test]
async fn c1_ollama_chat() {
    let reply = format!("{{\"model\":\"small\",\"message\":{{\"role\":\"assistant\",\"content\":\"{ANSWER}\"}},\"done\":true,\"done_reason\":\"stop\",\"prompt_eval_count\":60,\"eval_count\":15}}");
    let transport = Recording::new(vec![(200, &reply)]);
    let mut p = provider(
        Dialect::Ollama,
        "http://127.0.0.1:11434",
        true,
        transport.clone(),
        vec![],
    );
    p.key = Arc::new(|| Ok(None));
    let response = p.execute(request("small")).await.unwrap();
    let seen = transport.last();
    assert_eq!(seen.url, "http://127.0.0.1:11434/api/chat");
    assert!(seen.secrets.is_empty(), "a local model needs no credential");
    let body = seen.body.unwrap();
    assert_eq!(body["stream"], false);
    assert_eq!(body["options"]["num_predict"], 256);
    assert!(body["format"].is_object(), "the schema is passed as format");
    assert_eq!(
        (response.usage.input_tokens, response.usage.output_tokens),
        (60, 15)
    );
    assert!(p.capabilities().local);
}

// ---- C2: failures --------------------------------------------------------------------

#[tokio::test]
async fn c2_failures_are_normalized_and_carry_nothing_of_the_exchange() {
    let error_body = format!(
        "{{\"error\":{{\"message\":\"bad key {CANARY}\",\"type\":\"invalid_request_error\"}}}}"
    );
    for (status, body, expected) in [
        (401, error_body.as_str(), "auth_failed"),
        (403, error_body.as_str(), "permission_denied"),
        (404, error_body.as_str(), "model_not_found"),
        (429, error_body.as_str(), "rate_limited"),
        (500, error_body.as_str(), "provider_unavailable"),
        (529, error_body.as_str(), "provider_overloaded"),
        (302, "", "provider_unavailable"),
        (200, "<html>gateway</html>", "malformed_response"),
        (200, "{\"choices\":[]}", "malformed_response"),
        (200, "{\"choices\":[{\"message\":{\"content\":\"no json here\"},\"finish_reason\":\"stop\"}]}", "malformed_response"),
        (200, "{\"choices\":[{\"message\":{\"content\":\"[1,2]\"},\"finish_reason\":\"stop\"}]}", "malformed_response"),
        (200, "{\"choices\":[{\"message\":{\"content\":\"{\\\"a\\\":\"},\"finish_reason\":\"length\"}]}", "malformed_response"),
        (200, "{\"choices\":[{\"message\":{\"content\":\"\"},\"finish_reason\":\"content_filter\"}]}", "malformed_response"),
    ] {
        let transport = Recording::new(vec![(status, body)]);
        let p = provider(Dialect::OpenAi, "https://api.openai.com/v1", false, transport, vec![]);
        let error = p.execute(request("m1")).await.unwrap_err();
        assert_eq!(error.code(), expected, "{status} {body}");
        assert!(!format!("{error} {error:?}").contains("CANARY"), "{status}");
    }
    for (dialect, body) in [
        (Dialect::Anthropic, "{\"content\":[],\"stop_reason\":\"refusal\"}"),
        (Dialect::Anthropic, "{\"content\":[{\"type\":\"text\",\"text\":\"{\"}],\"stop_reason\":\"max_tokens\"}"),
        (Dialect::Gemini, "{\"promptFeedback\":{\"blockReason\":\"SAFETY\"}}"),
        (Dialect::Gemini, "{\"candidates\":[{\"finishReason\":\"SAFETY\"}]}"),
        (Dialect::Gemini, "{\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"{\"}]},\"finishReason\":\"MAX_TOKENS\"}]}"),
    ] {
        let p = provider(dialect, "https://api.example.com", false, Recording::new(vec![(200, body)]), vec![]);
        assert_eq!(p.execute(request("m")).await.unwrap_err().code(), "malformed_response", "{body}");
    }
    let p = provider(
        Dialect::Ollama,
        "http://127.0.0.1:11434",
        true,
        Recording::new(vec![(200, "{\"error\":\"model not loaded\"}")]),
        vec![],
    );
    assert_eq!(
        p.execute(request("m")).await.unwrap_err().code(),
        "provider_unavailable"
    );
}

#[tokio::test]
async fn a_missing_model_or_credential_stops_before_any_request() {
    let transport = Recording::new(vec![]);
    let mut p = provider(
        Dialect::OpenAi,
        "https://api.openai.com/v1",
        false,
        transport.clone(),
        vec![],
    );
    assert_eq!(
        p.execute(request("")).await.unwrap_err(),
        IntelligenceError::ModelNotFound
    );
    p.key = Arc::new(|| Err(IntelligenceError::CredentialMissing));
    assert_eq!(
        p.execute(request("m1")).await.unwrap_err(),
        IntelligenceError::CredentialMissing
    );
    assert_eq!(
        p.models().await.unwrap_err(),
        IntelligenceError::CredentialMissing
    );
    assert!(transport.seen.lock().unwrap().is_empty());
}

// ---- C3: model discovery and overrides ---------------------------------------------------

#[tokio::test]
async fn c3_models_come_from_the_provider_and_overrides_add_or_replace() {
    let transport = Recording::new(vec![(
        200,
        "{\"data\":[{\"id\":\"listed-b\"},{\"id\":\"listed-a\"},{\"object\":\"no id\"}]}",
    )]);
    let mut priced = caps(Some(true), Some(true));
    priced.input_price = Some(1.5);
    let mut overrides = with_caps("listed-a", priced.clone());
    overrides.extend(with_caps("only-configured", ModelCapabilities::default()));
    let p = provider(
        Dialect::OpenAi,
        "https://api.openai.com/v1",
        false,
        transport.clone(),
        overrides,
    );
    let models = p.models().await.unwrap();
    assert_eq!(transport.last().url, "https://api.openai.com/v1/models");
    assert_eq!(transport.last().method, "GET");
    assert_eq!(
        models
            .iter()
            .map(|m| (m.model_id.as_str(), m.source.as_str()))
            .collect::<Vec<_>>(),
        [
            ("listed-a", "override"),
            ("listed-b", "provider"),
            ("only-configured", "override")
        ]
    );
    assert_eq!(models[0].capabilities.input_price, Some(1.5));
    assert_eq!(
        models[1].capabilities,
        ModelCapabilities::default(),
        "a listing states no price and no limits: all unknown"
    );
    assert!(models.iter().all(|m| m.provider_id == "p"));
}

#[tokio::test]
async fn c3_listings_fill_in_only_what_they_state() {
    let anthropic = "{\"data\":[{\"id\":\"claude-x\",\"max_input_tokens\":200000,\"max_tokens\":64000,\"capabilities\":{\"structured_outputs\":{\"supported\":true}}}],\"has_more\":false}";
    let p = provider(
        Dialect::Anthropic,
        "https://api.anthropic.com",
        false,
        Recording::new(vec![(200, anthropic)]),
        vec![],
    );
    let models = p.models().await.unwrap();
    assert_eq!(
        (
            models[0].capabilities.context_window,
            models[0].capabilities.max_output_tokens,
            models[0].capabilities.json_schema
        ),
        (Some(200_000), Some(64_000), Some(true))
    );
    assert_eq!(
        models[0].capabilities.input_price, None,
        "no listing carries a price"
    );

    let gemini = "{\"models\":[{\"name\":\"models/gem-x\",\"inputTokenLimit\":1000000,\"outputTokenLimit\":65536,\"supportedGenerationMethods\":[\"generateContent\"]},{\"name\":\"models/embed-x\",\"inputTokenLimit\":8192,\"supportedGenerationMethods\":[\"embedContent\"]}]}";
    let transport = Recording::new(vec![(200, gemini)]);
    let p = provider(
        Dialect::Gemini,
        "https://generativelanguage.googleapis.com/v1beta",
        false,
        transport.clone(),
        vec![],
    );
    let models = p.models().await.unwrap();
    assert_eq!(
        transport.last().url,
        "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000"
    );
    assert_eq!(
        models
            .iter()
            .map(|m| (m.model_id.as_str(), m.capabilities.embeddings))
            .collect::<Vec<_>>(),
        [("embed-x", Some(true)), ("gem-x", Some(false))]
    );
    assert_eq!(models[1].capabilities.context_window, Some(1_000_000));

    let ollama = "{\"models\":[{\"name\":\"small:latest\",\"model\":\"small:latest\",\"size\":1}]}";
    let transport = Recording::new(vec![(200, ollama)]);
    let p = provider(
        Dialect::Ollama,
        "http://127.0.0.1:11434",
        true,
        transport.clone(),
        vec![],
    );
    assert_eq!(p.models().await.unwrap()[0].model_id, "small:latest");
    assert_eq!(transport.last().url, "http://127.0.0.1:11434/api/tags");
}

#[tokio::test]
async fn d6_health_is_one_listing_call_and_reports_the_code_only() {
    let p = provider(
        Dialect::OpenAi,
        "https://api.openai.com/v1",
        false,
        Recording::new(vec![(200, "{\"data\":[]}")]),
        vec![],
    );
    let health = p.health().await.unwrap();
    assert!(health.reachable && health.error_code.is_none());
    let p = provider(
        Dialect::OpenAi,
        "https://api.openai.com/v1",
        false,
        Recording::new(vec![(401, &format!("{{\"error\":\"{CANARY}\"}}"))]),
        vec![],
    );
    let health = p.health().await.unwrap();
    assert_eq!(
        (health.reachable, health.error_code.as_deref()),
        (false, Some("auth_failed"))
    );
    assert!(!format!("{health:?}").contains("CANARY"));
}

#[test]
fn kinds_map_to_dialects_and_fixed_hosts() {
    for (kind, endpoint) in [
        ("openai", Some("https://api.openai.com/v1")),
        ("anthropic", Some("https://api.anthropic.com")),
        (
            "gemini",
            Some("https://generativelanguage.googleapis.com/v1beta"),
        ),
        ("ollama", Some("http://127.0.0.1:11434")),
        ("openai-compatible", None),
        ("azure-openai", None),
    ] {
        assert_eq!(
            Dialect::from_kind(kind).unwrap().default_endpoint(),
            endpoint,
            "{kind}"
        );
    }
    assert_eq!(Dialect::from_kind("mock"), None);
    assert_eq!(Dialect::from_kind("skynet"), None);
    // The pure builders need no network either.
    let built = dialect::generate_request(
        Dialect::OpenAi,
        &request("m"),
        &ModelCapabilities::default(),
        None,
    );
    assert!(built.secret_headers.is_empty());
    assert_eq!(built.timeout_ms, 9_000);
}

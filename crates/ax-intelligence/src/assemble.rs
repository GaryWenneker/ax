//! From configuration to something that can run: providers with their pinned
//! endpoints and key sources, the model list with prices, the policy and the
//! path rules. A provider that cannot be set up is left out and named with
//! the reason; it never stops the others.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::budget::Price;
use crate::config::{IntelligenceConfig, ModelConfig};
use crate::contract::{IntelligencePolicy, ModelCapabilities, ModelDescriptor, CONTRACT_VERSION};
use crate::credentials::{CredentialRef, Credentials, SecretStore};
use crate::endpoint::{self, Resolve};
use crate::engine::ModelEntry;
use crate::policy::Target;
use crate::privacy::ClassRules;
use crate::provider::dialect::Dialect;
use crate::provider::http::Transport;
use crate::provider::mock::{MockProvider, MOCK_MODEL_ID};
use crate::provider::remote::{KeySource, RemoteProvider};
use crate::provider::IntelligenceProvider;
use crate::router::Candidate;

pub type EnvReader = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct Sources {
    pub transport: Arc<dyn Transport>,
    pub store: Arc<dyn SecretStore>,
    pub env: EnvReader,
    pub project_root: Option<PathBuf>,
    pub project_id: Option<String>,
}

pub struct Assembled {
    pub providers: BTreeMap<String, Arc<dyn IntelligenceProvider>>,
    pub models: Vec<ModelEntry>,
    pub policy: IntelligencePolicy,
    pub rules: ClassRules,
    /// Providers left out: name and the error code that says why.
    pub skipped: Vec<(String, String)>,
}

fn capabilities(model: &ModelConfig) -> ModelCapabilities {
    ModelCapabilities {
        context_window: model.context_window,
        max_output_tokens: model.max_output_tokens,
        structured_output: model.structured_output,
        json_schema: model.json_schema,
        reasoning: model.reasoning,
        embeddings: model.embeddings,
        input_price: model.input_price,
        output_price: model.output_price,
        price_currency: model.price_currency.clone(),
        ..ModelCapabilities::default()
    }
}

/// The policy that follows from the configuration. Its version is a hash of
/// everything in it, so a changed policy never reuses a cached result.
pub fn policy(config: &IntelligenceConfig) -> IntelligencePolicy {
    let s = &config.security;
    let mut hasher = blake3::Hasher::new();
    let text = format!(
        "{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{}",
        s.external_processing,
        s.allow_internal,
        s.allow_confidential,
        s.provider_allowlist,
        s.model_allowlist,
        s.exclude,
        s.classification,
        s.secret_detection,
        s.redaction,
        config.limits.max_request_bytes,
        config.limits.max_response_bytes,
    );
    hasher.update(text.as_bytes());
    IntelligencePolicy {
        schema_version: CONTRACT_VERSION,
        policy_version: hasher.finalize().to_hex()[..16].to_string(),
        external_processing: s.external_processing,
        allow_internal: s.allow_internal,
        allow_confidential: s.allow_confidential.clone(),
        provider_allowlist: s.provider_allowlist.clone(),
        model_allowlist: s.model_allowlist.clone(),
        exclude: s.exclude.clone(),
        max_request_bytes: config.limits.max_request_bytes,
        max_response_bytes: config.limits.max_response_bytes,
    }
}

fn key_source(reference: Option<CredentialRef>, sources: &Sources) -> KeySource {
    let store = Arc::clone(&sources.store);
    let env = Arc::clone(&sources.env);
    let root = sources.project_root.clone();
    let project = sources.project_id.clone();
    Arc::new(move || {
        let Some(reference) = &reference else {
            return Ok(None);
        };
        // Resolved for each call: a rotated credential is used at once.
        let credentials = Credentials {
            store: store.as_ref(),
            env: env.as_ref(),
            project_root: root.as_deref(),
            project_id: project.as_deref(),
        };
        credentials.resolve(reference).map(Some)
    })
}

/// Build everything the engine needs. Opens no socket; the one lookup it may
/// do is resolving a provider's host name through `resolver`.
pub fn assemble(
    config: &IntelligenceConfig,
    sources: &Sources,
    resolver: &dyn Resolve,
) -> Assembled {
    let mut out = Assembled {
        providers: BTreeMap::new(),
        models: Vec::new(),
        policy: policy(config),
        rules: ClassRules {
            exclude: config.security.exclude.clone(),
            classification: config.security.classification.clone(),
        },
        skipped: Vec::new(),
    };
    for (name, provider) in &config.providers {
        if !provider.enabled {
            continue;
        }
        let configured = config.models.get(name);
        if provider.kind == "mock" {
            out.providers
                .insert(name.clone(), Arc::new(MockProvider::named(name)));
            if configured.is_none_or(BTreeMap::is_empty) {
                out.models.push(ModelEntry {
                    candidate: Candidate {
                        target: Target {
                            provider_id: name.clone(),
                            model_id: MOCK_MODEL_ID.into(),
                            local: true,
                        },
                        capabilities: ModelCapabilities {
                            input_price: Some(0.0),
                            output_price: Some(0.0),
                            ..ModelCapabilities::default()
                        },
                        quality_rank: 100,
                    },
                    price: None,
                });
            }
        } else {
            let Some(dialect) = Dialect::from_kind(&provider.kind) else {
                out.skipped.push((name.clone(), "config_invalid".into()));
                continue;
            };
            let Some(url) = provider.endpoint.as_deref().or(dialect.default_endpoint()) else {
                out.skipped.push((name.clone(), "endpoint_missing".into()));
                continue;
            };
            let pinned = match endpoint::validate(
                url,
                provider.local,
                config.security.allow_loopback,
                resolver,
            ) {
                Ok(pinned) => pinned,
                Err(error) => {
                    out.skipped.push((name.clone(), error.code().into()));
                    continue;
                }
            };
            let reference = match provider
                .credential_ref
                .as_deref()
                .map(CredentialRef::parse)
                .transpose()
            {
                Ok(reference) => reference,
                Err(error) => {
                    out.skipped.push((name.clone(), error.code().into()));
                    continue;
                }
            };
            let overrides = configured
                .into_iter()
                .flatten()
                .map(|(model, settings)| ModelDescriptor {
                    provider_id: name.clone(),
                    model_id: model.clone(),
                    model_version: String::new(),
                    capabilities: capabilities(settings),
                    source: "override".into(),
                })
                .collect();
            out.providers.insert(
                name.clone(),
                Arc::new(RemoteProvider {
                    id: name.clone(),
                    dialect,
                    pinned,
                    local: provider.local,
                    transport: Arc::clone(&sources.transport),
                    key: key_source(reference, sources),
                    overrides,
                    max_response_bytes: config.limits.max_response_bytes,
                }),
            );
        }
        // Only a model the user configured is routed to. A listing alone
        // does not make a model eligible: it has no price.
        for (model, settings) in configured.into_iter().flatten() {
            let price = match (settings.input_price, settings.output_price) {
                (Some(input), Some(output)) => Some(Price {
                    input,
                    output,
                    currency: settings.price_currency.clone(),
                    version: "config".into(),
                }),
                _ => None,
            };
            out.models.push(ModelEntry {
                candidate: Candidate {
                    target: Target {
                        provider_id: name.clone(),
                        model_id: model.clone(),
                        local: provider.local,
                    },
                    capabilities: capabilities(settings),
                    quality_rank: settings.quality_rank,
                },
                price,
            });
        }
    }
    // The configured order is quality rank, then name: stable for `custom`.
    out.models.sort_by(|a, b| {
        (
            a.candidate.quality_rank,
            &a.candidate.target.provider_id,
            &a.candidate.target.model_id,
        )
            .cmp(&(
                b.candidate.quality_rank,
                &b.candidate.target.provider_id,
                &b.candidate.target.model_id,
            ))
    });
    out
}

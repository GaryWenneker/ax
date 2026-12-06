//! The `"intelligence"` key of `~/.ax/config.json` (user) and `<root>/ax.json`
//! (project). The user's file decides; a project file may only restrict it.
//! A broken configuration never stops ax: intelligence stays off and the
//! error is reported by `status`.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::contract::DataClass;
use crate::error::IntelligenceError;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;
pub const MAX_LEVEL: u8 = 4;
pub const PROVIDER_KINDS: &[&str] = &[
    "openai",
    "anthropic",
    "gemini",
    "openai-compatible",
    "ollama",
    "azure-openai",
    "mock",
];
pub const BUILTIN_PROFILES: &[&str] = &[
    "deterministic",
    "local",
    "fast",
    "balanced",
    "reasoning",
    "longContext",
    "embedding",
];

#[derive(Debug, Clone, PartialEq)]
pub struct BudgetConfig {
    pub currency: String,
    pub monthly_limit: f64,
    pub hard_limit: bool,
    pub fallback_to_local: bool,
    /// Price per million tokens used when a model has none. `None` refuses.
    pub unknown_price: Option<f64>,
    pub usd_per_eur: Option<f64>,
    /// What a Replica may spend per month on its own, in the budget
    /// currency. Without it a Replica makes no external call.
    pub offline_quota: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SecurityConfig {
    pub external_processing: bool,
    pub allow_internal: bool,
    pub allow_loopback: bool,
    pub secret_detection: bool,
    pub redaction: bool,
    pub audit_enabled: bool,
    pub cross_project_access: bool,
    /// Capabilities that may send `confidential` content to an external model.
    pub allow_confidential: Vec<String>,
    /// Empty means every configured provider.
    pub provider_allowlist: Vec<String>,
    /// Empty means every model.
    pub model_allowlist: Vec<String>,
    /// Paths that are never sent anywhere.
    pub exclude: Vec<String>,
    /// Path prefix to class.
    pub classification: BTreeMap<String, DataClass>,
}

/// What the user states about one model. Anything left out is unknown.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModelConfig {
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub structured_output: Option<bool>,
    pub json_schema: Option<bool>,
    pub reasoning: Option<bool>,
    pub embeddings: Option<bool>,
    /// Per million tokens, in `price_currency`. Both or neither.
    pub input_price: Option<f64>,
    pub output_price: Option<f64>,
    pub price_currency: String,
    /// Lower is better. 100 when not given.
    pub quality_rank: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    pub max_request_bytes: u64,
    pub max_response_bytes: u64,
    pub max_concurrency: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderConfig {
    pub kind: String,
    pub enabled: bool,
    pub endpoint: Option<String>,
    /// `env:NAME`, `keychain:NAME` or `file:/absolute/path`. Never a value.
    pub credential_ref: Option<String>,
    pub local: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileConfig {
    pub provider: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityConfig {
    pub enabled: bool,
    pub profile: String,
    pub fallback: String,
    pub require_approval: bool,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IntelligenceConfig {
    pub schema_version: u32,
    pub enabled: bool,
    pub level: u8,
    pub offline: bool,
    pub budget: BudgetConfig,
    pub security: SecurityConfig,
    pub providers: BTreeMap<String, ProviderConfig>,
    pub profiles: BTreeMap<String, ProfileConfig>,
    pub capabilities: BTreeMap<String, CapabilityConfig>,
    /// Provider name to model id to what the user states about that model.
    pub models: BTreeMap<String, BTreeMap<String, ModelConfig>>,
    pub limits: Limits,
}

impl Default for IntelligenceConfig {
    /// Off, level 0, nothing leaves the machine.
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            enabled: false,
            level: 0,
            offline: false,
            budget: BudgetConfig {
                currency: "EUR".into(),
                monthly_limit: 10.0,
                hard_limit: true,
                fallback_to_local: true,
                unknown_price: None,
                usd_per_eur: None,
                offline_quota: None,
            },
            security: SecurityConfig {
                external_processing: false,
                allow_internal: false,
                allow_loopback: false,
                secret_detection: true,
                redaction: true,
                audit_enabled: true,
                cross_project_access: false,
                allow_confidential: Vec::new(),
                provider_allowlist: Vec::new(),
                model_allowlist: Vec::new(),
                exclude: Vec::new(),
                classification: BTreeMap::new(),
            },
            providers: BTreeMap::new(),
            profiles: BTreeMap::new(),
            capabilities: BTreeMap::new(),
            models: BTreeMap::new(),
            limits: Limits {
                max_request_bytes: 256 * 1024,
                max_response_bytes: 1024 * 1024,
                max_concurrency: 4,
            },
        }
    }
}

/// The configuration in force, and why it is the default when it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub config: IntelligenceConfig,
    pub config_error: Option<IntelligenceError>,
}

impl IntelligenceConfig {
    /// True only when a request may be sent to a provider that is not on this
    /// machine: on, level 2 or higher, not offline, external processing on.
    pub fn external_allowed(&self) -> bool {
        self.enabled && self.level >= 2 && !self.offline && self.security.external_processing
    }

    /// True when a loopback provider (a local model) may be used.
    pub fn local_models_allowed(&self) -> bool {
        self.enabled && self.level >= 1 && self.security.allow_loopback
    }
}

pub const CAPABILITIES: &[&str] = &[
    "context",
    "neural",
    "memory",
    "specification",
    "plan",
    "replay",
    "agents",
    "predictive",
    "code",
    "scheduling",
    "learning",
    "crossProject",
];

const PROVIDER_KEYS: &[&str] = &["type", "enabled", "endpoint", "credentialRef", "local"];

type Object = serde_json::Map<String, Value>;

fn invalid(key: impl Into<String>, reason: &str) -> IntelligenceError {
    IntelligenceError::ConfigInvalid {
        key: key.into(),
        reason: reason.into(),
    }
}

fn object<'a>(value: &'a Value, key: &str) -> Result<&'a Object, IntelligenceError> {
    value
        .as_object()
        .ok_or_else(|| invalid(key, "must be an object"))
}

fn child<'a>(
    parent: &'a Object,
    name: &str,
    path: &str,
) -> Result<Option<&'a Object>, IntelligenceError> {
    match parent.get(name) {
        None => Ok(None),
        Some(value) => object(value, path).map(Some),
    }
}

fn set_bool(
    parent: &Object,
    name: &str,
    path: &str,
    target: &mut bool,
) -> Result<(), IntelligenceError> {
    if let Some(value) = parent.get(name) {
        *target = value
            .as_bool()
            .ok_or_else(|| invalid(path, "must be true or false"))?;
    }
    Ok(())
}

fn text<'a>(
    parent: &'a Object,
    name: &str,
    path: &str,
) -> Result<Option<&'a str>, IntelligenceError> {
    match parent.get(name) {
        None => Ok(None),
        Some(value) => value
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .map(Some)
            .ok_or_else(|| invalid(path, "must be a non-empty string")),
    }
}

/// A finite number that is `>= 0`, or `> 0` when `positive`.
fn number(
    parent: &Object,
    name: &str,
    path: &str,
    positive: bool,
) -> Result<Option<f64>, IntelligenceError> {
    let Some(value) = parent.get(name) else {
        return Ok(None);
    };
    let reason = if positive {
        "must be a number above 0"
    } else {
        "must be a number of 0 or more"
    };
    let number = value
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| invalid(path, reason))?;
    if number < 0.0 || (positive && number == 0.0) {
        return Err(invalid(path, reason));
    }
    Ok(Some(number))
}

fn set_list(
    parent: &Object,
    name: &str,
    path: &str,
    target: &mut Vec<String>,
) -> Result<(), IntelligenceError> {
    let Some(value) = parent.get(name) else {
        return Ok(());
    };
    let items = value
        .as_array()
        .ok_or_else(|| invalid(path, "must be a list of strings"))?;
    let mut out = Vec::new();
    for item in items {
        let text = item
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| invalid(path, "must be a list of strings"))?;
        if !out.iter().any(|seen: &String| seen == text) {
            out.push(text.to_string());
        }
    }
    *target = out;
    Ok(())
}

fn flag(parent: &Object, name: &str, path: &str) -> Result<Option<bool>, IntelligenceError> {
    match parent.get(name) {
        None => Ok(None),
        Some(value) => value
            .as_bool()
            .map(Some)
            .ok_or_else(|| invalid(format!("{path}.{name}"), "must be true or false")),
    }
}

fn model_config(path: &str, value: &Value) -> Result<ModelConfig, IntelligenceError> {
    const KEYS: &[&str] = &[
        "contextWindow",
        "maxOutputTokens",
        "structuredOutput",
        "jsonSchema",
        "reasoning",
        "embeddings",
        "inputPrice",
        "outputPrice",
        "priceCurrency",
        "qualityRank",
    ];
    let settings = object(value, path)?;
    if let Some(unknown) = settings.keys().find(|key| !KEYS.contains(&key.as_str())) {
        return Err(invalid(
            format!("{path}.{unknown}"),
            "is not a model setting",
        ));
    }
    let whole = |name: &str| -> Result<Option<u64>, IntelligenceError> {
        Ok(number(settings, name, &format!("{path}.{name}"), true)?.map(|n| n as u64))
    };
    let input_price = number(settings, "inputPrice", &format!("{path}.inputPrice"), false)?;
    let output_price = number(
        settings,
        "outputPrice",
        &format!("{path}.outputPrice"),
        false,
    )?;
    if input_price.is_some() != output_price.is_some() {
        let missing = if input_price.is_some() {
            "outputPrice"
        } else {
            "inputPrice"
        };
        return Err(invalid(
            format!("{path}.{missing}"),
            "a price needs both inputPrice and outputPrice",
        ));
    }
    let price_currency =
        text(settings, "priceCurrency", &format!("{path}.priceCurrency"))?.unwrap_or("USD");
    if !matches!(price_currency, "EUR" | "USD") {
        return Err(invalid(
            format!("{path}.priceCurrency"),
            "must be EUR or USD",
        ));
    }
    Ok(ModelConfig {
        context_window: whole("contextWindow")?,
        max_output_tokens: whole("maxOutputTokens")?,
        structured_output: flag(settings, "structuredOutput", path)?,
        json_schema: flag(settings, "jsonSchema", path)?,
        reasoning: flag(settings, "reasoning", path)?,
        embeddings: flag(settings, "embeddings", path)?,
        input_price,
        output_price,
        price_currency: price_currency.to_string(),
        quality_rank: whole("qualityRank")?
            .map_or(100, |rank| rank.min(u64::from(u32::MAX)) as u32),
    })
}

/// The reference is checked for its form only. The text is never put into an
/// error, because a pasted key would land here.
fn credential_ref(reference: &str) -> bool {
    if let Some(name) = reference.strip_prefix("env:") {
        return !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    }
    if let Some(name) = reference.strip_prefix("keychain:") {
        return !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
    }
    if let Some(path) = reference.strip_prefix("file:") {
        return path.starts_with('/') && path.len() > 1 && !path.contains("..");
    }
    false
}

fn provider(
    name: &str,
    value: &Value,
    base: Option<&ProviderConfig>,
) -> Result<ProviderConfig, IntelligenceError> {
    let path = format!("providers.{name}");
    let settings = object(value, &path)?;
    if let Some(unknown) = settings
        .keys()
        .find(|key| !PROVIDER_KEYS.contains(&key.as_str()))
    {
        return Err(invalid(
            format!("{path}.{unknown}"),
            "unknown provider setting; a credential is given by reference in credentialRef",
        ));
    }
    let kind = match (settings.get("type"), base) {
        (Some(value), _) => value
            .as_str()
            .filter(|kind| PROVIDER_KINDS.contains(kind))
            .ok_or_else(|| {
                invalid(
                    format!("{path}.type"),
                    "is not a provider type this build knows",
                )
            })?
            .to_string(),
        (None, Some(base)) => base.kind.clone(),
        (None, None) => return Err(invalid(format!("{path}.type"), "is required")),
    };
    let mut config = base.cloned().unwrap_or(ProviderConfig {
        local: matches!(kind.as_str(), "ollama" | "mock"),
        kind: kind.clone(),
        enabled: false,
        endpoint: None,
        credential_ref: None,
    });
    config.kind = kind;
    set_bool(
        settings,
        "enabled",
        &format!("{path}.enabled"),
        &mut config.enabled,
    )?;
    set_bool(
        settings,
        "local",
        &format!("{path}.local"),
        &mut config.local,
    )?;
    if let Some(endpoint) = text(settings, "endpoint", &format!("{path}.endpoint"))? {
        config.endpoint = Some(endpoint.to_string());
    }
    if let Some(value) = settings.get("credentialRef") {
        let reference = value.as_str().filter(|reference| credential_ref(reference)).ok_or_else(|| {
            invalid(
                format!("{path}.credentialRef"),
                "must be env:NAME, keychain:NAME or file:/absolute/path; a literal credential is not accepted",
            )
        })?;
        config.credential_ref = Some(reference.to_string());
    }
    Ok(config)
}

fn capability(
    name: &str,
    value: &Value,
    base: Option<&CapabilityConfig>,
    profiles: &BTreeMap<String, ProfileConfig>,
) -> Result<CapabilityConfig, IntelligenceError> {
    let path = format!("capabilities.{name}");
    if !CAPABILITIES.contains(&name) {
        return Err(invalid(path, "is not a capability this build knows"));
    }
    let settings = object(value, &path)?;
    let mut config = base.cloned().unwrap_or(CapabilityConfig {
        enabled: false,
        profile: "balanced".into(),
        fallback: "deterministic".into(),
        require_approval: true,
        timeout_ms: 30_000,
    });
    set_bool(
        settings,
        "enabled",
        &format!("{path}.enabled"),
        &mut config.enabled,
    )?;
    set_bool(
        settings,
        "requireApproval",
        &format!("{path}.requireApproval"),
        &mut config.require_approval,
    )?;
    if let Some(profile) = text(settings, "profile", &format!("{path}.profile"))? {
        if !BUILTIN_PROFILES.contains(&profile) && !profiles.contains_key(profile) {
            return Err(invalid(
                format!("{path}.profile"),
                "names a profile that does not exist",
            ));
        }
        config.profile = profile.to_string();
    }
    if let Some(fallback) = text(settings, "fallback", &format!("{path}.fallback"))? {
        config.fallback = fallback.to_string();
    }
    if let Some(timeout) = number(settings, "timeoutMs", &format!("{path}.timeoutMs"), true)? {
        config.timeout_ms = timeout as u64;
    }
    Ok(config)
}

/// Lay `value` over `base`, validating every setting it names.
fn apply(
    base: &IntelligenceConfig,
    value: &Value,
) -> Result<IntelligenceConfig, IntelligenceError> {
    let root = object(value, "intelligence")?;
    let mut config = base.clone();
    if let Some(version) = root.get("schemaVersion") {
        if version.as_u64() != Some(u64::from(CONFIG_SCHEMA_VERSION)) {
            return Err(invalid(
                "schemaVersion",
                "is not a configuration version this build reads",
            ));
        }
    }
    set_bool(root, "enabled", "enabled", &mut config.enabled)?;
    set_bool(root, "offline", "offline", &mut config.offline)?;
    if let Some(level) = root.get("level") {
        config.level = level
            .as_u64()
            .filter(|level| *level <= u64::from(MAX_LEVEL))
            .ok_or_else(|| invalid("level", "must be a whole number from 0 to 4"))?
            as u8;
    }
    if let Some(budget) = child(root, "budget", "budget")? {
        if let Some(currency) = text(budget, "currency", "budget.currency")? {
            if !matches!(currency, "EUR" | "USD") {
                return Err(invalid("budget.currency", "must be EUR or USD"));
            }
            config.budget.currency = currency.to_string();
        }
        if let Some(limit) = number(budget, "monthlyLimit", "budget.monthlyLimit", false)? {
            config.budget.monthly_limit = limit;
        }
        set_bool(
            budget,
            "hardLimit",
            "budget.hardLimit",
            &mut config.budget.hard_limit,
        )?;
        set_bool(
            budget,
            "fallbackToLocal",
            "budget.fallbackToLocal",
            &mut config.budget.fallback_to_local,
        )?;
        if let Some(price) = number(budget, "unknownPrice", "budget.unknownPrice", true)? {
            config.budget.unknown_price = Some(price);
        }
        if let Some(rate) = number(budget, "usdPerEur", "budget.usdPerEur", true)? {
            config.budget.usd_per_eur = Some(rate);
        }
        if let Some(quota) = number(budget, "offlineQuota", "budget.offlineQuota", false)? {
            config.budget.offline_quota = Some(quota);
        }
    }
    if let Some(security) = child(root, "security", "security")? {
        let s = &mut config.security;
        set_bool(
            security,
            "externalProcessing",
            "security.externalProcessing",
            &mut s.external_processing,
        )?;
        set_bool(
            security,
            "allowInternal",
            "security.allowInternal",
            &mut s.allow_internal,
        )?;
        set_bool(
            security,
            "allowLoopback",
            "security.allowLoopback",
            &mut s.allow_loopback,
        )?;
        set_bool(
            security,
            "secretDetection",
            "security.secretDetection",
            &mut s.secret_detection,
        )?;
        set_bool(
            security,
            "redaction",
            "security.redaction",
            &mut s.redaction,
        )?;
        set_bool(
            security,
            "auditEnabled",
            "security.auditEnabled",
            &mut s.audit_enabled,
        )?;
        set_bool(
            security,
            "crossProjectAccess",
            "security.crossProjectAccess",
            &mut s.cross_project_access,
        )?;
        set_list(
            security,
            "allowConfidential",
            "security.allowConfidential",
            &mut s.allow_confidential,
        )?;
        set_list(
            security,
            "providerAllowlist",
            "security.providerAllowlist",
            &mut s.provider_allowlist,
        )?;
        set_list(
            security,
            "modelAllowlist",
            "security.modelAllowlist",
            &mut s.model_allowlist,
        )?;
        set_list(security, "exclude", "security.exclude", &mut s.exclude)?;
        if let Some(map) = child(security, "classification", "security.classification")? {
            for (prefix, class) in map {
                let class = serde_json::from_value::<DataClass>(class.clone()).map_err(|_| {
                    invalid(
                        format!("security.classification.{prefix}"),
                        "must be public, internal, confidential, restricted or secret",
                    )
                })?;
                s.classification.insert(prefix.clone(), class);
            }
        }
        if let Some(unknown) = s
            .allow_confidential
            .iter()
            .find(|name| !CAPABILITIES.contains(&name.as_str()))
        {
            return Err(invalid(
                "security.allowConfidential",
                &format!("`{unknown}` is not a capability"),
            ));
        }
    }
    if let Some(providers) = child(root, "providers", "providers")? {
        for (name, value) in providers {
            let parsed = provider(name, value, base.providers.get(name))?;
            config.providers.insert(name.clone(), parsed);
        }
    }
    if let Some(profiles) = child(root, "profiles", "profiles")? {
        for (name, value) in profiles {
            let path = format!("profiles.{name}");
            let settings = object(value, &path)?;
            let provider = text(settings, "provider", &format!("{path}.provider"))?
                .filter(|provider| config.providers.contains_key(*provider))
                .ok_or_else(|| {
                    invalid(
                        format!("{path}.provider"),
                        "names a provider that is not configured",
                    )
                })?;
            let model = text(settings, "model", &format!("{path}.model"))?
                .ok_or_else(|| invalid(format!("{path}.model"), "is required"))?;
            config.profiles.insert(
                name.clone(),
                ProfileConfig {
                    provider: provider.to_string(),
                    model: model.to_string(),
                },
            );
        }
    }
    if let Some(limits) = child(root, "limits", "limits")? {
        if let Some(bytes) = number(limits, "maxRequestBytes", "limits.maxRequestBytes", true)? {
            config.limits.max_request_bytes = bytes as u64;
        }
        if let Some(bytes) = number(limits, "maxResponseBytes", "limits.maxResponseBytes", true)? {
            config.limits.max_response_bytes = bytes as u64;
        }
        if let Some(count) = number(limits, "maxConcurrency", "limits.maxConcurrency", true)? {
            config.limits.max_concurrency = (count as u32).max(1);
        }
    }
    if let Some(models) = child(root, "models", "models")? {
        for (provider, value) in models {
            let path = format!("models.{provider}");
            if !config.providers.contains_key(provider) {
                return Err(invalid(path, "names a provider that is not configured"));
            }
            for (model, value) in object(value, &path)? {
                let parsed = model_config(&format!("{path}.{model}"), value)?;
                config
                    .models
                    .entry(provider.clone())
                    .or_default()
                    .insert(model.clone(), parsed);
            }
        }
    }
    if let Some(capabilities) = child(root, "capabilities", "capabilities")? {
        for (name, value) in capabilities {
            let parsed = capability(name, value, base.capabilities.get(name), &config.profiles)?;
            config.capabilities.insert(name.clone(), parsed);
        }
    }
    Ok(config)
}

/// The first setting where `project` allows more than `user` does.
fn escalation(user: &IntelligenceConfig, project: &IntelligenceConfig) -> Option<String> {
    let raised = |was: bool, is: bool| is && !was;
    let lowered = |was: bool, is: bool| was && !is;
    let (u, p) = (&user.security, &project.security);
    let checks = [
        (raised(user.enabled, project.enabled), "enabled"),
        (project.level > user.level, "level"),
        (lowered(user.offline, project.offline), "offline"),
        (
            raised(u.external_processing, p.external_processing),
            "security.externalProcessing",
        ),
        (
            raised(u.allow_internal, p.allow_internal),
            "security.allowInternal",
        ),
        (
            raised(u.allow_loopback, p.allow_loopback),
            "security.allowLoopback",
        ),
        (
            raised(u.cross_project_access, p.cross_project_access),
            "security.crossProjectAccess",
        ),
        (
            lowered(u.secret_detection, p.secret_detection),
            "security.secretDetection",
        ),
        (lowered(u.redaction, p.redaction), "security.redaction"),
        (
            lowered(u.audit_enabled, p.audit_enabled),
            "security.auditEnabled",
        ),
        (
            project.budget.monthly_limit > user.budget.monthly_limit,
            "budget.monthlyLimit",
        ),
        (
            lowered(user.budget.hard_limit, project.budget.hard_limit),
            "budget.hardLimit",
        ),
        (
            project.budget.unknown_price != user.budget.unknown_price,
            "budget.unknownPrice",
        ),
        (
            project.budget.offline_quota.unwrap_or(0.0) > user.budget.offline_quota.unwrap_or(0.0),
            "budget.offlineQuota",
        ),
    ];
    if let Some((_, key)) = checks.iter().find(|(hit, _)| *hit) {
        return Some((*key).to_string());
    }
    let subset = |inner: &[String], outer: &[String]| inner.iter().all(|item| outer.contains(item));
    let lists = [
        // A project may forbid more, never less.
        (!subset(&u.exclude, &p.exclude), "security.exclude"),
        (
            !subset(&p.allow_confidential, &u.allow_confidential),
            "security.allowConfidential",
        ),
        // An empty allowlist means "all": a project may narrow it, and may
        // narrow a non-empty one only to a subset.
        (
            if u.provider_allowlist.is_empty() {
                false
            } else {
                p.provider_allowlist.is_empty()
                    || !subset(&p.provider_allowlist, &u.provider_allowlist)
            },
            "security.providerAllowlist",
        ),
        (
            if u.model_allowlist.is_empty() {
                false
            } else {
                p.model_allowlist.is_empty() || !subset(&p.model_allowlist, &u.model_allowlist)
            },
            "security.modelAllowlist",
        ),
        (
            // A project may raise the class of a path. It may not lower one
            // the user set, and it may not declare a new path public.
            u.classification.iter().any(|(prefix, class)| {
                p.classification
                    .get(prefix)
                    .is_none_or(|theirs| theirs < class)
            }) || p.classification.iter().any(|(prefix, class)| {
                !u.classification.contains_key(prefix) && *class < DataClass::Internal
            }),
            "security.classification",
        ),
        (
            project.limits.max_request_bytes > user.limits.max_request_bytes,
            "limits.maxRequestBytes",
        ),
        (
            project.limits.max_response_bytes > user.limits.max_response_bytes,
            "limits.maxResponseBytes",
        ),
        (
            project.limits.max_concurrency > user.limits.max_concurrency,
            "limits.maxConcurrency",
        ),
        // Prices and capabilities decide what a call costs; only the user states them.
        (project.models != user.models, "models"),
    ];
    if let Some((_, key)) = lists.iter().find(|(hit, _)| *hit) {
        return Some((*key).to_string());
    }
    // A project may switch a provider off. It may not add one, point one
    // somewhere else, or change which credential it uses.
    for (name, provider) in &project.providers {
        let allowed = user.providers.get(name).is_some_and(|base| {
            let mut switched_off = base.clone();
            switched_off.enabled = false;
            provider == base || *provider == switched_off
        });
        if !allowed {
            return Some(format!("providers.{name}"));
        }
    }
    None
}

/// Parse and validate one `"intelligence"` object.
pub fn parse(value: &Value) -> Result<IntelligenceConfig, IntelligenceError> {
    apply(&IntelligenceConfig::default(), value)
}

fn off(error: IntelligenceError) -> Loaded {
    Loaded {
        config: IntelligenceConfig::default(),
        config_error: Some(error),
    }
}

/// Combine the user's object with the project's. The project may lower the
/// level, switch things off and go offline; anything that widens what the
/// user allowed is `config_escalation`.
pub fn resolve(user: Option<&Value>, project: Option<&Value>) -> Loaded {
    let base = match user.map(parse).transpose() {
        Ok(base) => base.unwrap_or_default(),
        Err(error) => return off(error),
    };
    let Some(project) = project else {
        return Loaded {
            config: base,
            config_error: None,
        };
    };
    let merged = match apply(&base, project) {
        Ok(merged) => merged,
        Err(error) => return off(error),
    };
    match escalation(&base, &merged) {
        Some(key) => off(IntelligenceError::ConfigEscalation { key }),
        None => Loaded {
            config: merged,
            config_error: None,
        },
    }
}

/// The `"intelligence"` value of one JSON file. A missing file is `None`.
fn read_key(path: &Path, label: &str) -> Result<Option<Value>, IntelligenceError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(invalid(label, "could not be read")),
    };
    let mut value: Value =
        serde_json::from_str(&text).map_err(|_| invalid(label, "is not valid JSON"))?;
    Ok(value.get_mut("intelligence").map(Value::take))
}

/// Read both files. A missing file or a missing key is the default. Reads
/// only; never creates a file or a directory.
pub fn load(user_config: Option<&Path>, project_root: &Path) -> Loaded {
    let user = match user_config
        .map(|path| read_key(path, "config.json"))
        .transpose()
    {
        Ok(user) => user.flatten(),
        Err(error) => return off(error),
    };
    let project = match read_key(&project_root.join("ax.json"), "ax.json") {
        Ok(project) => project,
        Err(error) => return off(error),
    };
    resolve(user.as_ref(), project.as_ref())
}

/// What `ax intelligence status --json` prints for the configuration part.
/// A credential reference is shown by its kind only.
pub fn status(loaded: &Loaded) -> Value {
    let config = &loaded.config;
    let config_error = match &loaded.config_error {
        None => Value::Null,
        Some(error) => {
            let key = match error {
                IntelligenceError::ConfigInvalid { key, .. }
                | IntelligenceError::ConfigEscalation { key } => Value::String(key.clone()),
                _ => Value::Null,
            };
            serde_json::json!({ "code": error.code(), "key": key, "message": error.to_string() })
        }
    };
    let providers: Object = config
        .providers
        .iter()
        .map(|(name, provider)| {
            let credential = provider
                .credential_ref
                .as_deref()
                .and_then(|reference| reference.split(':').next())
                .unwrap_or("none");
            let row = serde_json::json!({
                "type": provider.kind,
                "enabled": provider.enabled,
                "local": provider.local,
                "credential": credential,
            });
            (name.clone(), row)
        })
        .collect();
    let capabilities: Object = config
        .capabilities
        .iter()
        .map(|(name, capability)| {
            let row =
                serde_json::json!({ "enabled": capability.enabled, "profile": capability.profile });
            (name.clone(), row)
        })
        .collect();
    let models: Vec<Value> = config
        .models
        .iter()
        .flat_map(|(provider, models)| {
            models.iter().map(move |(model, settings)| {
                serde_json::json!({
                    "provider": provider,
                    "model": model,
                    "qualityRank": settings.quality_rank,
                    "inputPrice": settings.input_price,
                    "outputPrice": settings.output_price,
                    "priceCurrency": settings.price_currency,
                    "contextWindow": settings.context_window,
                    "maxOutputTokens": settings.max_output_tokens,
                    "jsonSchema": settings.json_schema,
                    "structuredOutput": settings.structured_output,
                    "reasoning": settings.reasoning,
                    "embeddings": settings.embeddings,
                })
            })
        })
        .collect();
    serde_json::json!({
        "schemaVersion": CONFIG_SCHEMA_VERSION,
        "enabled": config.enabled,
        "level": config.level,
        "offline": config.offline,
        "externalAllowed": config.external_allowed(),
        "localModelsAllowed": config.local_models_allowed(),
        "configError": config_error,
        "budget": {
            "currency": config.budget.currency,
            "monthlyLimit": config.budget.monthly_limit,
            "hardLimit": config.budget.hard_limit,
        },
        "providers": providers,
        "capabilities": capabilities,
        "security": {
            "externalProcessing": config.security.external_processing,
            "allowInternal": config.security.allow_internal,
            "allowLoopback": config.security.allow_loopback,
            "secretDetection": config.security.secret_detection,
            "redaction": config.security.redaction,
            "auditEnabled": config.security.audit_enabled,
            "crossProjectAccess": config.security.cross_project_access,
            "allowConfidential": config.security.allow_confidential,
            "providerAllowlist": config.security.provider_allowlist,
            "modelAllowlist": config.security.model_allowlist,
            "exclude": config.security.exclude,
        },
        "limits": {
            "maxRequestBytes": config.limits.max_request_bytes,
            "maxResponseBytes": config.limits.max_response_bytes,
            "maxConcurrency": config.limits.max_concurrency,
        },
        "models": models,
    })
}

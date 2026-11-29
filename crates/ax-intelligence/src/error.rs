use thiserror::Error;

/// Every failure a caller can see. `code()` is stable and is what the CLI,
/// the MCP tool and the REST layer print; the message never holds a header
/// value, a request body or a credential.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum IntelligenceError {
    #[error("intelligence is disabled")]
    Disabled,
    #[error("configuration is invalid at `{key}`: {reason}")]
    ConfigInvalid { key: String, reason: String },
    #[error("project configuration may not raise `{key}` above the user's value")]
    ConfigEscalation { key: String },
    #[error("schema version {found} is not supported (this build reads {supported})")]
    UnsupportedSchemaVersion { found: u64, supported: u32 },
    #[error("the request passed its deadline")]
    Timeout,
    #[error("the request was cancelled")]
    Cancelled,
    #[error("offline mode: nothing leaves this machine")]
    OfflineMode,
    #[error("permission denied")]
    PermissionDenied,
    #[error("provider or model is not on the allowlist")]
    ProviderNotAllowed,
    #[error("the provider rejected the credential")]
    AuthFailed,
    #[error("the provider does not know this model")]
    ModelNotFound,
    #[error("the provider is rate limiting")]
    RateLimited { retry_after_ms: Option<u64> },
    #[error("the provider is unavailable")]
    ProviderUnavailable,
    #[error("the provider is overloaded")]
    ProviderOverloaded,
    #[error("the provider rejected the request as malformed")]
    RequestRejected,
    #[error("the provider's answer is not usable: {0}")]
    MalformedResponse(String),
    #[error("a budget that applies to this request is exhausted")]
    BudgetExceeded,
    #[error("the model has no known price")]
    PriceUnknown,
    #[error("the budget currency needs an exchange rate that is not configured")]
    CurrencyRateMissing,
    #[error("no credential store is available")]
    CredentialStoreUnavailable,
    #[error("the credential reference points at nothing")]
    CredentialMissing,
    #[error("the credential file is not safe to use: {0}")]
    CredentialUnsafe(&'static str),
    #[error("the request cannot run without content that is classified secret")]
    BlockedSecret,
    #[error("the request or the response is larger than the configured limit")]
    TooLarge,
    #[error("no provider can take this request")]
    NoProvider,
    #[error("this node cannot coordinate the shared budget")]
    BudgetCoordinationUnavailable,
    #[error("storage: {0}")]
    Storage(String),
    #[error("not implemented")]
    NotImplemented,
}

impl IntelligenceError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::ConfigInvalid { .. } => "config_invalid",
            Self::ConfigEscalation { .. } => "config_escalation",
            Self::UnsupportedSchemaVersion { .. } => "unsupported_schema_version",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::OfflineMode => "offline_mode",
            Self::PermissionDenied => "permission_denied",
            Self::ProviderNotAllowed => "provider_not_allowed",
            Self::AuthFailed => "auth_failed",
            Self::ModelNotFound => "model_not_found",
            Self::RateLimited { .. } => "rate_limited",
            Self::ProviderUnavailable => "provider_unavailable",
            Self::ProviderOverloaded => "provider_overloaded",
            Self::RequestRejected => "request_rejected",
            Self::MalformedResponse(_) => "malformed_response",
            Self::BudgetExceeded => "budget_exceeded",
            Self::PriceUnknown => "price_unknown",
            Self::CurrencyRateMissing => "currency_rate_missing",
            Self::CredentialStoreUnavailable => "credential_store_unavailable",
            Self::CredentialMissing => "credential_missing",
            Self::CredentialUnsafe(_) => "credential_unsafe",
            Self::BlockedSecret => "blocked_secret",
            Self::TooLarge => "too_large",
            Self::NoProvider => "no_provider",
            Self::BudgetCoordinationUnavailable => "budget_coordination_unavailable",
            Self::Storage(_) => "storage",
            Self::NotImplemented => "not_implemented",
        }
    }
}

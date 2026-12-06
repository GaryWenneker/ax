//! Coherence of the capability registry (`ax_remote_client::capability`) with
//! what this crate actually serves: the tool schemas and the dispatch in
//! `ToolHandler::call_tool`. The remote-only definitions and the remote tiers
//! are checked in `remote::server` (`registry_tier_tests`).

use ax_remote_client::capability::{self, RemoteTier, CAPABILITIES};
use serde_json::Value;

use crate::tool_schemas::{
    capture_tool, explore_tool, extra_tools, guard_tool, preflight_tool, rules_tool, skill_tool,
};

/// Every schema this build advertises, local catalog.
fn schema_names() -> Vec<String> {
    let mut tools: Vec<Value> = vec![
        explore_tool(),
        preflight_tool(),
        capture_tool(),
        rules_tool(),
        skill_tool(),
        guard_tool(),
    ];
    tools.extend(extra_tools());
    tools
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect()
}

/// Whether the Cargo feature a registry entry needs is on in this build.
fn feature_enabled(feature: Option<&str>) -> bool {
    match feature {
        None => true,
        Some("intelligence") => cfg!(feature = "intelligence"),
        Some("replication") => cfg!(feature = "replication"),
        Some(other) => panic!("registry names unknown feature {other}"),
    }
}

/// The tool names of the literal arms of the dispatch `match` in
/// `ToolHandler::call_tool`.
fn dispatch_arms() -> Vec<String> {
    let source = include_str!("tools.rs");
    let start = source
        .find("pub async fn call_tool(")
        .expect("call_tool in tools.rs");
    let rest = &source[start..];
    let end = rest
        .find("_ => Err(format!(\"unknown tool: {}\", name))")
        .expect("the unknown-tool arm of call_tool");
    rest[..end]
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            if !line.starts_with("\"ax_") || !line.contains("=>") {
                return None;
            }
            line[1..].split('"').next().map(str::to_owned)
        })
        .collect()
}

#[test]
fn every_schema_has_a_registry_entry() {
    let names = schema_names();
    assert!(names.len() >= 80, "schema list looks truncated: {names:?}");
    for name in &names {
        let c = capability::get(name)
            .unwrap_or_else(|| panic!("{name} has a schema but no registry entry"));
        assert!(
            feature_enabled(c.feature),
            "{name} is advertised although its feature is off"
        );
        assert!(
            !matches!(c.remote, RemoteTier::RemoteOnly(_)),
            "{name} is in the local catalog but registered as remote-only"
        );
    }
}

#[test]
fn every_local_registry_entry_has_a_schema() {
    let names = schema_names();
    for c in CAPABILITIES {
        if matches!(c.remote, RemoteTier::RemoteOnly(_)) {
            // Own `definition()`: checked in `remote::server`.
            continue;
        }
        let has_schema = names.iter().any(|n| n == c.id);
        if feature_enabled(c.feature) {
            assert!(has_schema, "{} is registered but has no schema", c.id);
        } else {
            assert!(
                !has_schema,
                "{} has a schema although its feature is off",
                c.id
            );
        }
    }
}

#[test]
fn every_dispatch_arm_is_registered() {
    let arms = dispatch_arms();
    assert!(arms.len() >= 60, "dispatch parse looks wrong: {arms:?}");
    for name in &arms {
        assert!(
            capability::get(name).is_some(),
            "call_tool dispatches {name}, which is not registered"
        );
    }
}

#[test]
fn every_local_registry_entry_is_dispatched() {
    let arms = dispatch_arms();
    let source = include_str!("tools.rs");
    assert!(
        source.contains("name if name.starts_with(\"ax_neural_\") =>"),
        "the ax_neural_ prefix arm moved; update this test"
    );
    for c in CAPABILITIES {
        if matches!(c.remote, RemoteTier::RemoteOnly(_)) {
            continue;
        }
        assert!(
            arms.iter().any(|a| a == c.id) || c.id.starts_with("ax_neural_"),
            "{} is registered but call_tool has no arm for it",
            c.id
        );
    }
}

#[test]
fn discovery_tiers_only_name_local_tools() {
    let names = schema_names();
    for c in CAPABILITIES {
        if c.discovery == capability::Discovery::Unlisted {
            continue;
        }
        assert!(
            names.iter().any(|n| n == c.id),
            "{} has a discovery tier but no schema",
            c.id
        );
    }
}

#[cfg(feature = "intelligence")]
#[test]
fn every_intelligence_error_code_maps_into_the_taxonomy() {
    use ax_intelligence::error::IntelligenceError as E;
    use ax_remote_client::capability::ErrorCode;
    let all = [
        E::Disabled,
        E::ConfigInvalid {
            key: "k".into(),
            reason: "r".into(),
        },
        E::ConfigEscalation { key: "k".into() },
        E::UnsupportedSchemaVersion {
            found: 9,
            supported: 1,
        },
        E::Timeout,
        E::Cancelled,
        E::OfflineMode,
        E::PermissionDenied,
        E::ProviderNotAllowed,
        E::AuthFailed,
        E::ModelNotFound,
        E::RateLimited {
            retry_after_ms: None,
        },
        E::ProviderUnavailable,
        E::ProviderOverloaded,
        E::RequestRejected,
        E::MalformedResponse("m".into()),
        E::BudgetExceeded,
        E::PriceUnknown,
        E::CurrencyRateMissing,
        E::CredentialStoreUnavailable,
        E::CredentialMissing,
        E::CredentialUnsafe("u"),
        E::BlockedSecret,
        E::TooLarge,
        E::NoProvider,
        E::BudgetCoordinationUnavailable,
        E::Storage("s".into()),
        E::NotImplemented,
    ];
    for error in &all {
        assert!(
            ErrorCode::from_intelligence_code(error.code()).is_some(),
            "{} has no taxonomy code",
            error.code()
        );
    }
    assert_eq!(
        ErrorCode::from_intelligence_code(E::Disabled.code()),
        Some(ErrorCode::Disabled)
    );
    assert_eq!(
        ErrorCode::from_intelligence_code(E::PermissionDenied.code()),
        Some(ErrorCode::Unauthorised)
    );
    assert_eq!(
        ErrorCode::from_intelligence_code(E::Timeout.code()),
        Some(ErrorCode::TimeoutUncertain)
    );
}

/// P02-F001: every code the memory provider layer (`ax_memory::provider`) can
/// emit is an ADR-002 taxonomy code. ax-memory cannot depend on
/// `ax-remote-client`, so its list is checked here, where both are linked.
#[test]
fn memory_provider_codes_are_taxonomy_codes() {
    use ax_memory::provider::{ExecuteError, ProviderError};
    use ax_remote_client::capability::ErrorCode;

    let taxonomy: Vec<&str> = ErrorCode::ALL.iter().map(|c| c.as_str()).collect();
    assert_eq!(
        ProviderError::CODES.to_vec(),
        taxonomy,
        "ax-memory's provider codes drifted from ErrorCode"
    );

    let errors = vec![
        ProviderError::Unsupported { reason: "r".into() },
        ProviderError::Disabled { reason: "r".into() },
        ProviderError::Unavailable { reason: "r".into() },
        ProviderError::Unauthenticated { reason: "r".into() },
        ProviderError::Unauthorised { reason: "r".into() },
        ProviderError::Prohibited { reason: "r".into() },
        ProviderError::Invalid { reason: "r".into() },
        ProviderError::Conflict { reason: "r".into() },
        ProviderError::TimeoutUncertain { reason: "r".into() },
        ProviderError::Internal {
            message: "m".into(),
        },
    ];
    // No wildcard: a new variant fails to compile until it is listed above.
    for error in &errors {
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
    let mut executes: Vec<ExecuteError> =
        errors.iter().cloned().map(ExecuteError::Refused).collect();
    executes.push(ExecuteError::Cancelled {
        attempts: Vec::new(),
    });
    executes.push(ExecuteError::Exhausted {
        attempts: Vec::new(),
    });
    for execute in &executes {
        match execute {
            ExecuteError::Refused(_)
            | ExecuteError::Cancelled { .. }
            | ExecuteError::Exhausted { .. } => {}
        }
    }
    let emitted = errors
        .iter()
        .map(ProviderError::code)
        .chain(executes.iter().map(ExecuteError::code));
    for code in emitted {
        assert!(
            ErrorCode::parse(code).is_some(),
            "memory provider code {code} is not an ADR-002 code"
        );
    }
    assert_eq!(
        ErrorCode::parse(
            ExecuteError::Cancelled {
                attempts: Vec::new()
            }
            .code()
        ),
        Some(ErrorCode::TimeoutUncertain)
    );
}

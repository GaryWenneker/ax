//! Checks on one definition that need no database.

use crate::error::{Error, Result};
use crate::model::{AgentDefinition, LimitPatch, Network, Patch, Scope};

const LIST_FIELDS: [&str; 5] = ["fallbacks", "skills", "rules", "specs", "plans"];
/// Longest name, in characters.
pub const MAX_NAME: usize = 120;
/// Longest description, in characters.
pub const MAX_DESCRIPTION: usize = 2000;
/// Longest instructions, in characters.
pub const MAX_INSTRUCTIONS: usize = 200_000;
/// Highest retry count a layer may set.
pub const MAX_RETRIES: u64 = 10;

fn invalid<T>(text: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(text.into()))
}

/// `^[a-z0-9][a-z0-9-]{0,63}$`
pub fn valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    let plain = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    bytes.len() <= 64
        && bytes.first().is_some_and(plain)
        && bytes.iter().all(|byte| plain(byte) || *byte == b'-')
}

fn positive<T: PartialOrd + Default>(field: &str, limit: LimitPatch<T>) -> Result<()> {
    match limit {
        Some(Some(value))
            if value.partial_cmp(&T::default()) != Some(std::cmp::Ordering::Greater) =>
        {
            invalid(format!("{field} must be above 0"))
        }
        _ => Ok(()),
    }
}

fn named(field: &str, items: Option<&[String]>) -> Result<()> {
    match items {
        Some(items) if items.iter().any(|item| item.trim().is_empty()) => {
            invalid(format!("{field} holds an empty id"))
        }
        _ => Ok(()),
    }
}

/// The checks that apply to any layer: a definition, a project override or a
/// vendor override.
pub fn patch(patch: &Patch) -> Result<()> {
    if patch
        .instructions
        .as_ref()
        .is_some_and(|text| text.chars().count() > MAX_INSTRUCTIONS)
    {
        return invalid(format!(
            "instructions are longer than {MAX_INSTRUCTIONS} characters"
        ));
    }
    if let Some(field) = patch
        .list_mode
        .keys()
        .find(|field| !LIST_FIELDS.contains(&field.as_str()))
    {
        return invalid(format!("listMode names {field}, which is not a list field"));
    }
    named("skills", patch.skills.as_deref())?;
    named("rules", patch.rules.as_deref())?;
    named("specs", patch.specs.as_deref())?;
    named("plans", patch.plans.as_deref())?;
    if patch
        .fallbacks
        .iter()
        .flatten()
        .any(|fallback| fallback.vendor.trim().is_empty())
    {
        return invalid("fallbacks holds an empty vendor");
    }
    if let Some(Network::Allowlist(hosts)) = patch
        .permissions
        .as_ref()
        .and_then(|permissions| permissions.network.as_ref())
    {
        if hosts.iter().any(|host| host.trim().is_empty()) {
            return invalid("permissions.network holds an empty host");
        }
    }
    if let Some(budget) = &patch.budget {
        match budget.max_cost_usd {
            Some(Some(cost)) if !cost.is_finite() => {
                return invalid("budget.maxCostUsd must be a finite number")
            }
            limit => positive("budget.maxCostUsd", limit)?,
        }
        positive("budget.maxInputTokens", budget.max_input_tokens)?;
        positive("budget.maxOutputTokens", budget.max_output_tokens)?;
        positive("budget.maxDurationSecs", budget.max_duration_secs)?;
        positive("budget.maxTurns", budget.max_turns)?;
    }
    if let Some(policy) = &patch.execution_policy {
        positive("executionPolicy.timeoutSecs", policy.timeout_secs)?;
        if policy
            .max_retries
            .flatten()
            .is_some_and(|retries| retries > MAX_RETRIES)
        {
            return invalid(format!("executionPolicy.maxRetries is above {MAX_RETRIES}"));
        }
    }
    Ok(())
}

/// Check one definition for the scope it is stored in.
/// A variable name: a letter or `_`, then letters, digits and `_`.
pub fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn definition(definition: &AgentDefinition, scope: Scope) -> Result<()> {
    if !valid_id(&definition.id) {
        return invalid(format!(
            "id {:?} must be 1 to 64 of a-z, 0-9 and -, and not start with -",
            definition.id
        ));
    }
    let name = definition.name.trim().chars().count();
    if name == 0 || name > MAX_NAME {
        return invalid(format!("name must be 1 to {MAX_NAME} characters"));
    }
    if definition.description.chars().count() > MAX_DESCRIPTION {
        return invalid(format!(
            "description is longer than {MAX_DESCRIPTION} characters"
        ));
    }
    if definition
        .parent
        .as_ref()
        .is_some_and(|parent| !valid_id(parent))
    {
        return invalid("parent is not a valid agent id");
    }
    if scope == Scope::Global {
        for (field, items) in [("specs", &definition.specs), ("plans", &definition.plans)] {
            if items.as_ref().is_some_and(|items| !items.is_empty()) {
                return invalid(format!(
                    "{field} belong to a project; a global agent cannot name them"
                ));
            }
        }
    }
    for key in definition.grants.keys() {
        let known = match key.strip_prefix("env:") {
            Some(name) => valid_env_name(name),
            None => crate::model::GRANT_KEYS.contains(&key.as_str()),
        };
        if !known {
            return invalid(format!(
                "grants names {key:?}; use network, filesystem, git, deploy, tools, fs-destructive or env:<NAME>"
            ));
        }
    }
    let asked = definition
        .execution_policy
        .iter()
        .chain(
            definition
                .vendor_overrides
                .values()
                .filter_map(|v| v.execution_policy.as_ref()),
        )
        .flat_map(|policy| policy.env.iter().flatten());
    for name in asked {
        if !valid_env_name(name) {
            return invalid(format!(
                "executionPolicy.env names {name:?}, which is not a variable name"
            ));
        }
    }
    patch(&definition.patch())?;
    for (vendor, vendor_override) in &definition.vendor_overrides {
        if !valid_id(vendor) {
            return invalid(format!(
                "vendorOverrides names {vendor:?}, which is not a valid vendor id"
            ));
        }
        patch(&vendor_override.patch())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::parse_definition;

    fn check(body: serde_json::Value, scope: Scope) -> Result<()> {
        definition(&parse_definition(&body.to_string())?, scope)
    }

    fn refused(body: serde_json::Value, word: &str) {
        let error = check(body.clone(), Scope::Project).expect_err("the body is refused");
        assert!(matches!(error, Error::Invalid(_)), "{body}: {error:?}");
        assert!(error.to_string().contains(word), "{body}: {error}");
    }

    fn accepted(body: serde_json::Value) {
        check(body.clone(), Scope::Project).unwrap_or_else(|error| panic!("{body}: {error}"));
    }

    #[test]
    fn a_name_is_1_to_120_characters_after_trim() {
        refused(serde_json::json!({ "id": "a", "name": "   " }), "name");
        refused(
            serde_json::json!({ "id": "a", "name": "n".repeat(121) }),
            "name",
        );
        accepted(serde_json::json!({ "id": "a", "name": "n".repeat(120) }));
        accepted(serde_json::json!({ "id": "a", "name": format!("  {}  ", "é".repeat(120)) }));
        accepted(serde_json::json!({ "id": "a", "name": "n" }));
    }

    #[test]
    fn description_and_instructions_have_a_length_limit() {
        refused(
            serde_json::json!({ "id": "a", "name": "A", "description": "d".repeat(2001) }),
            "description",
        );
        accepted(serde_json::json!({ "id": "a", "name": "A", "description": "é".repeat(2000) }));
        refused(
            serde_json::json!({ "id": "a", "name": "A", "instructions": "i".repeat(200_001) }),
            "instructions",
        );
        accepted(
            serde_json::json!({ "id": "a", "name": "A", "instructions": "é".repeat(200_000) }),
        );
    }

    #[test]
    fn a_parent_and_a_vendor_name_are_ids() {
        refused(
            serde_json::json!({ "id": "a", "name": "A", "parent": "Not Valid" }),
            "parent",
        );
        refused(
            serde_json::json!({ "id": "a", "name": "A", "vendorOverrides": { "Claude Code": {} } }),
            "vendorOverrides",
        );
        accepted(serde_json::json!({ "id": "a", "name": "A", "parent": "b",
                                     "vendorOverrides": { "claude": {} } }));
    }

    #[test]
    fn list_mode_names_only_list_fields() {
        refused(
            serde_json::json!({ "id": "a", "name": "A", "listMode": { "model": "append" } }),
            "listMode",
        );
        for field in LIST_FIELDS {
            accepted(
                serde_json::json!({ "id": "a", "name": "A", "listMode": { field: "append" } }),
            );
        }
    }

    #[test]
    fn an_empty_id_in_a_list_is_refused() {
        for field in ["skills", "rules", "specs", "plans"] {
            refused(
                serde_json::json!({ "id": "a", "name": "A", field: ["x", " "] }),
                field,
            );
            accepted(serde_json::json!({ "id": "a", "name": "A", field: ["x"] }));
        }
        refused(
            serde_json::json!({ "id": "a", "name": "A", "fallbacks": [{ "vendor": " " }] }),
            "fallbacks",
        );
        refused(
            serde_json::json!({ "id": "a", "name": "A",
                                "permissions": { "network": { "allowlist": ["a.example", ""] } } }),
            "network",
        );
        accepted(
            serde_json::json!({ "id": "a", "name": "A", "fallbacks": [{ "vendor": "codex" }],
                                     "permissions": { "network": { "allowlist": ["a.example"] } } }),
        );
    }

    #[test]
    fn a_limit_is_above_zero() {
        for field in [
            "maxCostUsd",
            "maxInputTokens",
            "maxOutputTokens",
            "maxDurationSecs",
            "maxTurns",
        ] {
            refused(
                serde_json::json!({ "id": "a", "name": "A", "budget": { field: 0 } }),
                field,
            );
            accepted(serde_json::json!({ "id": "a", "name": "A", "budget": { field: 1 } }));
            accepted(serde_json::json!({ "id": "a", "name": "A", "budget": { field: null } }));
        }
        refused(
            serde_json::json!({ "id": "a", "name": "A", "budget": { "maxCostUsd": -0.5 } }),
            "maxCostUsd",
        );
        accepted(serde_json::json!({ "id": "a", "name": "A", "budget": { "maxCostUsd": 0.01 } }));
        refused(
            serde_json::json!({ "id": "a", "name": "A", "executionPolicy": { "timeoutSecs": 0 } }),
            "timeoutSecs",
        );
        accepted(
            serde_json::json!({ "id": "a", "name": "A", "executionPolicy": { "timeoutSecs": 1 } }),
        );
    }

    #[test]
    fn a_cost_limit_is_a_finite_number() {
        let mut body = parse_definition(r#"{"id":"a","name":"A"}"#).unwrap();
        for cost in [f64::INFINITY, f64::NAN] {
            body.budget = Some(crate::model::BudgetPatch {
                max_cost_usd: Some(Some(cost)),
                ..Default::default()
            });
            assert!(
                matches!(definition(&body, Scope::Project), Err(Error::Invalid(text)) if text.contains("finite"))
            );
        }
    }

    #[test]
    fn retries_stop_at_10() {
        refused(
            serde_json::json!({ "id": "a", "name": "A", "executionPolicy": { "maxRetries": 11 } }),
            "maxRetries",
        );
        for retries in [0, 10] {
            accepted(serde_json::json!({ "id": "a", "name": "A",
                                         "executionPolicy": { "maxRetries": retries } }));
        }
    }

    #[test]
    fn a_vendor_override_is_checked_like_any_layer() {
        refused(
            serde_json::json!({ "id": "a", "name": "A",
                "vendorOverrides": { "claude": { "budget": { "maxTurns": 0 } } } }),
            "maxTurns",
        );
    }

    #[test]
    fn a_project_agent_may_name_specs_and_plans_and_a_global_one_may_not() {
        let body = serde_json::json!({ "id": "a", "name": "A", "specs": ["s"], "plans": ["p"] });
        accepted(body.clone());
        assert!(check(body, Scope::Global).is_err());
        check(
            serde_json::json!({ "id": "a", "name": "A", "specs": [], "plans": [] }),
            Scope::Global,
        )
        .unwrap();
    }
}

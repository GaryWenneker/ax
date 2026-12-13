//! The coding-agent subscription this machine is signed in with, read from the
//! agent's own account file. Claude Code keeps the signed-in account in
//! `~/.claude.json` under `oauthAccount`; ax reads only the billing type, the
//! organization type and the rate-limit tier from it (never a token, name or
//! address), so the Usage page can say "you pay Claude Max 20x" instead of
//! comparing API list prices with a budget.

use serde::Serialize;
use serde_json::Value;

/// A subscription plan ax found on this machine.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionPlan {
    /// `claude`, `copilot`, …
    pub vendor: String,
    /// Shown as is, e.g. `Claude Max 20x`.
    pub name: String,
    /// The plan's public monthly list price in USD, when ax knows it.
    pub monthly_usd: Option<f64>,
    /// Where ax read it, e.g. `~/.claude.json`.
    pub source: String,
}

/// Reads the Claude Code account fields. `None` when the file has no signed-in
/// account or the account does not pay through a subscription (API key or
/// Console billing).
pub fn claude_plan_from_account(root: &Value) -> Option<SubscriptionPlan> {
    let account = root.get("oauthAccount")?;
    let field = |k: &str| {
        account
            .get(k)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default()
    };
    let billing = field("billingType");
    let org = field("organizationType");
    let tier = {
        let user = field("userRateLimitTier");
        if user.is_empty() {
            field("organizationRateLimitTier")
        } else {
            user
        }
    };
    let (name, monthly_usd) = match org.as_str() {
        "claude_max" if tier.contains("20x") => ("Claude Max 20x", Some(200.0)),
        "claude_max" if tier.contains("5x") => ("Claude Max 5x", Some(100.0)),
        "claude_max" => ("Claude Max", None),
        "claude_pro" => ("Claude Pro", Some(20.0)),
        "claude_team" => ("Claude Team", None),
        "claude_enterprise" => ("Claude Enterprise", None),
        _ => return None,
    };
    // A Max/Pro organization type is a plan even when the billing type is
    // missing; an explicit non-subscription billing type (API usage) is not.
    if !billing.is_empty() && !billing.contains("subscription") {
        return None;
    }
    Some(SubscriptionPlan {
        vendor: "claude".into(),
        name: name.into(),
        monthly_usd,
        source: "~/.claude.json".into(),
    })
}

/// The Claude plan of the user running ax, from `~/.claude.json`.
pub fn detect_claude_plan() -> Option<SubscriptionPlan> {
    let path = ax_utils::paths::home_dir()?.join(".claude.json");
    let text = std::fs::read_to_string(path).ok()?;
    let root: Value = serde_json::from_str(&text).ok()?;
    claude_plan_from_account(&root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn account(fields: Value) -> Value {
        json!({ "oauthAccount": fields, "other": 1 })
    }

    #[test]
    fn max_20x_on_a_stripe_subscription_is_found_with_its_price() {
        let plan = claude_plan_from_account(&account(json!({
            "billingType": "stripe_subscription",
            "organizationType": "claude_max",
            "organizationRateLimitTier": "default_claude_max_20x",
            "userRateLimitTier": null,
            "emailAddress": "someone@example.com"
        })))
        .unwrap();
        assert_eq!(plan.name, "Claude Max 20x");
        assert_eq!(plan.monthly_usd, Some(200.0));
        assert_eq!(plan.vendor, "claude");
    }

    #[test]
    fn max_5x_and_pro_have_their_own_price() {
        let five = claude_plan_from_account(&account(json!({
            "billingType": "stripe_subscription",
            "organizationType": "claude_max",
            "organizationRateLimitTier": "default_claude_max_5x"
        })))
        .unwrap();
        assert_eq!((five.name.as_str(), five.monthly_usd), ("Claude Max 5x", Some(100.0)));
        let pro = claude_plan_from_account(&account(json!({
            "billingType": "apple_subscription",
            "organizationType": "claude_pro"
        })))
        .unwrap();
        assert_eq!((pro.name.as_str(), pro.monthly_usd), ("Claude Pro", Some(20.0)));
    }

    #[test]
    fn api_billing_no_account_and_unknown_types_are_not_a_plan() {
        assert!(claude_plan_from_account(&json!({})).is_none());
        assert!(claude_plan_from_account(&account(json!({
            "billingType": "prepaid",
            "organizationType": "claude_max"
        })))
        .is_none());
        assert!(claude_plan_from_account(&account(json!({
            "billingType": "stripe_subscription",
            "organizationType": "api"
        })))
        .is_none());
    }

    #[test]
    fn a_team_plan_has_no_known_price() {
        let team = claude_plan_from_account(&account(json!({
            "billingType": "stripe_subscription",
            "organizationType": "claude_team"
        })))
        .unwrap();
        assert_eq!(team.monthly_usd, None);
    }
}
